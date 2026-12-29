//! A connection whose sign-in or key the service refuses is marked in the provider settings until
//! it answers again or the player gives a new key, for every kind of connection, however the reply
//! was asked for, and across a restart.

use futures_util::future::BoxFuture;
use futures_util::StreamExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use sylvia_agent::provider_resolver::{LocalDiscovery, ResolverSources, RuntimeHooks};
use sylvia_base::{yaml, CodedError};
use sylvia_domain::authority::WriterRole;
use sylvia_domain::session::{SessionRecord, SessionRecordFields};
use sylvia_owner::providers::OwnerProviders;
use sylvia_owner::services::ProviderResolver;
use sylvia_provider::config::env::Environment;
use sylvia_provider::config::protection::Seal;
use sylvia_provider::config::provider_settings::{
    canonical_model_id, now_isoformat, provider_settings, ConfigSources,
};
use sylvia_provider::config::provider_writes::{
    note_sign_in, remove_provider_settings, save_provider_settings, SaveProvider,
};
use sylvia_provider::config::{ConfigFailure, Data};
use sylvia_provider::error::{ErrorKind, ProviderError};
use sylvia_provider::provider::{ChunkStream, Provider, ProviderRequest};
use sylvia_provider::registry::ProviderFactory;
use sylvia_provider::reply::provider_error_reply;
use sylvia_provider::types::{ModelInfo, ProviderConfig, ProviderResponse, ProviderStreamChunk};
use sylvia_provider::ProviderResult;

struct PlainSeal;

impl Seal for PlainSeal {
    fn seal(&self, value: &[u8], _decrypt: bool) -> Result<Vec<u8>, ConfigFailure> {
        Ok(value.to_vec())
    }
}

struct NoRuntimes;

impl RuntimeHooks for NoRuntimes {
    fn refresh_subscription_reasoning(&self, _storage_root: &Path) -> bool {
        false
    }

    fn discover_local_models<'a>(
        &'a self,
        _request: LocalDiscovery<'a>,
    ) -> BoxFuture<'a, Result<Data, ConfigFailure>> {
        Box::pin(async { Ok(Data::Dict(Vec::new())) })
    }
}

/// How the service meets the next request.
type Next = Arc<Mutex<Option<ProviderError>>>;

struct Service {
    model: ModelInfo,
    next: Next,
}

impl Service {
    fn failure(&self) -> Option<ProviderError> {
        self.next.lock().unwrap().clone()
    }
}

impl Provider for Service {
    fn model_info(&self) -> Option<&ModelInfo> {
        Some(&self.model)
    }

    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        Box::pin(async { self.failure().map_or_else(|| Ok(ProviderResponse::default()), Err) })
    }

    fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
        let item = self.failure().map_or_else(|| Ok(ProviderStreamChunk::content("The door opens.")), Err);
        Box::pin(futures_util::stream::iter([item]))
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

struct Services(Next);

impl ProviderFactory for Services {
    fn create(&self, config: ProviderConfig) -> Result<Arc<dyn Provider>, CodedError> {
        Ok(Arc::new(Service { model: config.models[0].clone(), next: self.0.clone() }))
    }
}

/// An owner's settings file with one connection of each kind.
struct Owner {
    folder: PathBuf,
    sources: ResolverSources,
    next: Next,
}

const CONNECTIONS: [(&str, &str, &str); 3] = [
    ("chatgpt_subscription", "codex_app_server", "https://chatgpt.com"),
    ("claude_runtime", "claude_code", "https://claude.ai"),
    ("openai", "responses", "https://api.openai.com/v1"),
];

impl Owner {
    fn new() -> Self {
        let mut suffix = [0u8; 8];
        getrandom::getrandom(&mut suffix).unwrap();
        let folder = std::env::temp_dir().join(format!("sylvia-refused-{}", hex::encode(suffix)));
        std::fs::create_dir(&folder).unwrap();
        let mut text = String::from("providers:\n");
        for (id, transport, base_url) in CONNECTIONS {
            text += &format!(
                "  {id}:\n    enabled: true\n    base_url: {base_url}\n    models:\n    \
                 - {{id: m, transport: {transport}, supported_reasoning_efforts: []}}\n"
            );
        }
        std::fs::write(folder.join("config.yaml"), text).unwrap();
        let sources = ResolverSources {
            default_config: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/config.yaml"),
            seal: Arc::new(PlainSeal),
            env: Environment::default(),
        };
        Self { folder, sources, next: Arc::default() }
    }

    fn path(&self) -> PathBuf {
        self.folder.join("config.yaml")
    }

    fn sources(&self) -> ConfigSources<'_> {
        ConfigSources {
            default_config: &self.sources.default_config,
            seal: self.sources.seal.as_ref(),
            env: &self.sources.env,
        }
    }

    /// The owner as it starts: nothing is remembered but the settings file.
    fn start(&self) -> OwnerProviders {
        OwnerProviders::with(
            self.path(),
            self.sources.clone(),
            Arc::new(Services(self.next.clone())),
            Arc::new(NoRuntimes),
        )
    }

    fn marked(&self) -> Vec<String> {
        let page = provider_settings(self.sources(), &self.path()).unwrap();
        let Some(Data::List(rows)) = page.get_str("configured") else { panic!("no connections") };
        rows.iter()
            .filter(|row| row.get_str("sign_in_refused").is_some())
            .map(|row| row.get_str("provider_id").and_then(Data::as_str).unwrap().to_owned())
            .collect()
    }

    /// The words of a connection's mark.
    fn mark(&self, id: &str) -> String {
        let page = provider_settings(self.sources(), &self.path()).unwrap();
        let Some(Data::List(rows)) = page.get_str("configured") else { panic!("no connections") };
        let row =
            rows.iter().find(|row| row.get_str("provider_id").and_then(Data::as_str) == Some(id)).unwrap();
        row.get_str("sign_in_refused").unwrap().get_str("mark").and_then(Data::as_str).unwrap().to_owned()
    }

    /// Ask for a reply on this connection, streamed or whole.
    /// Returns what the player reads when it fails.
    async fn ask(
        &self,
        providers: &OwnerProviders,
        id: &str,
        streamed: bool,
        meets: Option<ErrorKind>,
    ) -> Option<String> {
        self.meet(providers, id, streamed, meets.map(|kind| ProviderError::new(kind, "told by the service")))
            .await
    }

    async fn meet(
        &self,
        providers: &OwnerProviders,
        id: &str,
        streamed: bool,
        meets: Option<ProviderError>,
    ) -> Option<String> {
        let fails = meets.is_some();
        *self.next.lock().unwrap() = meets;
        let session = SessionRecord::new(SessionRecordFields {
            session_id: "s".into(),
            campaign_id: Some("c".into()),
            role: WriterRole::Dm,
            provider_id: id.into(),
            model_id: canonical_model_id(id, "m"),
            ..SessionRecordFields::default()
        })
        .unwrap();
        let provider = match providers.resolve(&session).await {
            Ok(provider) => provider,
            Err(error) => panic!("{id}: {}", error.message),
        };
        let request = ProviderRequest::new(Vec::new());
        let failed = if streamed {
            provider.generate_stream(request).next().await.unwrap().err()
        } else {
            provider.generate(request).await.err()
        };
        assert_eq!(failed.is_some(), fails);
        failed.map(|error| provider_error_reply(&error, None).message)
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[tokio::test]
async fn a_refused_connection_is_marked_until_it_answers() {
    let words = [
        (
            "ChatGPT refused this sign-in. Sign in again in Settings, then retry. Saved work is kept.",
            "ChatGPT refused this sign-in. Its models can’t be used until you sign in again.",
        ),
        (
            "Claude refused this sign-in. Sign in again in Settings, then retry. Saved work is kept.",
            "Claude refused this sign-in. Its models can’t be used until you sign in again.",
        ),
        (
            "The service refused this connection’s key. Enter a new key in Settings, then retry. Saved work is kept.",
            "The service refused this connection’s key. Its models can’t be used until you enter a new one.",
        ),
    ];
    for ((id, _, _), (told, marked)) in CONNECTIONS.into_iter().zip(words) {
        for streamed in [true, false] {
            let owner = Owner::new();
            let before = std::fs::read(owner.path()).unwrap();
            let providers = owner.start();
            owner.ask(&providers, id, streamed, None).await;
            assert_eq!(std::fs::read(owner.path()).unwrap(), before, "a working reply writes nothing");
            let said = owner.ask(&providers, id, streamed, Some(ErrorKind::Authentication)).await;
            assert_eq!(said.as_deref(), Some(told));
            assert_eq!(owner.mark(id), marked);
            assert_eq!(owner.marked(), [id], "only the refused connection");
            // The note names the connection and nothing else: not what the service said, no account, no key.
            let text = std::fs::read_to_string(owner.path()).unwrap();
            let saved = yaml::safe_load(&text).unwrap().to_data().ok().flatten().unwrap();
            let kept = saved.as_dict().unwrap().iter().map(|(key, _)| key.as_str().unwrap());
            assert_eq!(kept.collect::<Vec<_>>(), ["providers", "refused_sign_ins"]);
            let Some(Data::List(noted)) = saved.get_str("refused_sign_ins") else { panic!("{text}") };
            assert_eq!(noted.iter().map(|noted| noted.as_str()).collect::<Vec<_>>(), [Some(id)]);
            assert!(!text.contains("told by the service"), "{text}");
            // After a restart, and after failures that say nothing about the sign-in.
            let providers = owner.start();
            for other in [ErrorKind::RateLimit, ErrorKind::Connection, ErrorKind::Provider] {
                owner.ask(&providers, id, streamed, Some(other)).await;
                assert_eq!(owner.marked(), [id], "{other:?}");
            }
            owner.ask(&providers, id, streamed, None).await;
            assert!(owner.marked().is_empty(), "{id} answered");
        }
    }
}

/// A service that asks for a long wait is told by its connection's name, for every kind of connection, and
/// nothing is marked. A failure of another kind names no connection.
#[tokio::test]
async fn a_wait_the_service_asked_for_is_told_by_the_connections_name() {
    for (id, _, _) in CONNECTIONS {
        let owner = Owner::new();
        let providers = owner.start();
        for streamed in [true, false] {
            let asked = |seconds| Some(ProviderError::rate_limit("told by the service", Some(seconds)));
            for (seconds, wait) in [(3_660.0, "61 minutes"), (86_400.0, "24 hours")] {
                let said = owner.meet(&providers, id, streamed, asked(seconds)).await.unwrap();
                let rest =
                    format!(" asked for a wait of about {wait}. Try again later, or choose another model.");
                let name = said.strip_suffix(&rest).unwrap_or_else(|| panic!("{id}: {said}"));
                assert!(!name.is_empty() && name != "The service", "{id}: {said}");
            }
            let short = owner.meet(&providers, id, streamed, asked(59.0)).await.unwrap();
            assert!(!short.contains("asked for a wait") && !short.contains("59"), "{short}");
            assert!(owner.marked().is_empty(), "{id}");
        }
    }
}

/// A request the service refused while the key is good: the reply says why, and nothing is marked. A mark
/// that was there stays until the connection answers.
#[tokio::test]
async fn a_refused_request_marks_no_connection() {
    let bodies = [
        (r#"{"error": {"metadata": {"reasons": ["x"], "flagged_input": "secret"}}}"#, "its content check"),
        (r#"{"error": {"type": "permission_error"}}"#, "isn’t allowed to use this model"),
        (r#"{"error": {"metadata": {"limit_source": "key"}}}"#, "its spending limit is reached"),
        (r#"{"error": {"message": "forbidden"}}"#, "no reason that Sylvia knows"),
    ];
    for (id, _, _) in CONNECTIONS {
        let owner = Owner::new();
        let providers = owner.start();
        let refused = |body: &str| {
            ProviderError::new(ErrorKind::Authentication, "told by the service").refused_with(
                403,
                body.as_bytes(),
                None,
            )
        };
        for streamed in [true, false] {
            for (body, why) in bodies {
                let said = owner.meet(&providers, id, streamed, Some(refused(body))).await.unwrap();
                assert!(
                    said.starts_with("The service refused this request: ") && said.contains(why),
                    "{said}"
                );
                assert!(!said.contains("new key") && !said.contains("Sign in again"), "{said}");
                assert!(owner.marked().is_empty(), "{id}: {said}");
            }
        }
        owner.ask(&providers, id, true, Some(ErrorKind::Authentication)).await;
        owner.meet(&providers, id, true, Some(refused(bodies[0].0))).await;
        assert_eq!(owner.marked(), [id], "the key is still refused");
    }
}

#[tokio::test]
async fn an_account_nobody_is_signed_in_to_is_not_told_it_was_refused() {
    for (id, account) in [("chatgpt_subscription", "ChatGPT"), ("claude_runtime", "Claude")] {
        let owner = Owner::new();
        let providers = owner.start();
        let said =
            owner.meet(&providers, id, true, Some(ProviderError::signed_out("told by the service"))).await;
        let words = format!(
            "You’re not signed in to {account}. Sign in from Settings, then retry. Saved work is kept."
        );
        assert_eq!(said, Some(words));
        assert!(owner.marked().is_empty(), "{id}");
    }
}

#[test]
fn a_new_key_or_removing_the_connection_takes_the_mark_away() {
    let owner = Owner::new();
    let (sources, path) = (owner.sources(), owner.path());
    let text = |value: &str| Data::Str(value.into());
    let save = |credential: Data| {
        let request = SaveProvider {
            provider_id: text("openai"),
            preset_id: text("openai"),
            base_url: text("https://api.openai.com/v1"),
            credential,
            model_id: text("m"),
            transport: text("responses"),
            ..SaveProvider::default()
        };
        save_provider_settings(sources, &path, &request, &now_isoformat).unwrap();
    };
    save(text("first-key"));
    note_sign_in(sources, &path, "openai", true).unwrap();
    note_sign_in(sources, &path, "claude_runtime", true).unwrap();
    save(Data::None);
    assert_eq!(owner.marked(), ["claude_runtime", "openai"], "the same key is still refused");
    save(text("second-key"));
    assert_eq!(owner.marked(), ["claude_runtime"]);
    remove_provider_settings(sources, &path, &text("claude_runtime")).unwrap();
    assert!(!std::fs::read_to_string(&path).unwrap().contains("refused_sign_ins"));
}
