//! The Combat Lab: one prebuilt fight, played in a browser page on Sylvia's own engine.
//!
//! The page is the desktop app's play page. Where the desktop app answers it from its owner
//! process, this crate does, in the page itself: the player's commands through `sylvia-commands`,
//! as every host answers them, and the Game Master's turns from the fight's own rules
//! ([`fight`], [`host`]), with no model.
//!
//! A fight is data: a saved campaign, its Ruleset's prepared rules ([`rules_file`]) and the fight's
//! file. This crate names no Ruleset, tool or creature.

#![warn(unreachable_pub)]

pub mod fight;
pub mod host;
#[cfg(not(target_family = "wasm"))]
pub mod make;
#[cfg(target_family = "wasm")]
mod page;
mod page_reads;
#[cfg(not(target_family = "wasm"))]
mod reads;
pub mod rules_file;

use fight::Fight;
use serde_json::json;
use std::path::Path;
use std::sync::Arc;
use sylvia_app::authority::campaign_reads::CampaignReads;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::{CodedError, CodedResult, Json};
use sylvia_commands::page_params::page_params;
use sylvia_commands::params::{field, parse};
use sylvia_commands::{answer, CommandHost, PlayerCommand};
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

/// The Sylvia this is.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Whose store a fight's saved campaign is.
pub const OWNER: &str = "combat-lab";

struct Seeded(sylvia_engine::dice_stream::DiceStream);

impl sylvia_engine::dice::RollSource for Seeded {
    fn randint(&mut self, a: i128, b: i128) -> sylvia_engine::error::EngineResult<i128> {
        self.0.randint(a, b)
    }
}

/// An open fight.
pub struct Lab {
    runtime: tokio::runtime::Runtime,
    host: CommandHost,
    reads: CampaignReads,
    fight: Fight,
    response: Option<host::Response>,
    /// Responses begun, the fight's own first one included.
    answered: usize,
    _thread: StoreThread,
    _dice: Option<sylvia_engine::dice::RollSourceGuard>,
}

impl Lab {
    /// Open the saved campaign at `saved`. `files` is a folder laid out as the repository, for the
    /// files a command may read; `dice` fixes the rolls, for a test.
    pub fn open(saved: &Path, fight: Fight, files: &Path, dice: Option<i128>) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(|error| error.to_string())?;
        let saved = saved.to_owned();
        let (store, thread) =
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&saved, None))
                .map_err(|error| error.to_string())?;
        // A response in the page is never disconnected from it.
        store.narration().set_disconnect_grace(3600.0).map_err(|error| error.to_string())?;
        let dice = match dice {
            Some(seed) => Some(
                sylvia_engine::dice::install_roll_source(Box::new(Seeded(
                    sylvia_engine::dice_stream::DiceStream::from_i128(seed),
                )))
                .map_err(|error| format!("{error:?}"))?,
            ),
            None => None,
        };
        let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(files)));
        Ok(Self {
            runtime,
            reads: CampaignReads::new(store.clone()),
            host: CommandHost { owner_id: OWNER.into(), store, saved_characters: None, bundled },
            fight,
            response: None,
            answered: 1,
            _thread: thread,
            _dice: dice,
        })
    }

    /// Take the Ruleset's rules from a rules file, so no read parses the runtime's YAML.
    pub fn use_rules(&mut self, file: &[u8]) -> Result<(), String> {
        let rules_file::Rules { package, ruleset } = rules_file::read(file)?;
        let bytes = self.runtime_bytes(&package)?;
        sylvia_app::package_runtime::keep_prepared_rules(&package.0, &bytes, ruleset)
            .map_err(|error| format!("{error:?}"))
    }

    /// The rules file for one of the fight's packages.
    pub fn rules_file(&mut self, package: (String, String, String)) -> Result<Vec<u8>, String> {
        let bytes = self.runtime_bytes(&package)?;
        let ruleset = sylvia_app::package_runtime::prepared_rules(&package.0, &bytes)
            .map_err(|error| format!("{error:?}"))?;
        rules_file::write(&rules_file::Rules { package, ruleset })
    }

    /// What the Ruleset of one of the fight's packages declares it keeps, if it declares it.
    #[cfg(not(target_family = "wasm"))]
    fn declared(
        &self,
        package: &(String, String, String),
    ) -> Result<Option<sylvia_engine::ruleset::state_kinds::Declarations>, String> {
        let rules = sylvia_app::package_runtime::prepared_rules(&package.0, &self.runtime_bytes(package)?)
            .map_err(|error| format!("{error:?}"))?;
        let rules = sylvia_base::yaml::Data::Dict(rules);
        Ok(sylvia_engine::ruleset::state_kinds::Declarations::read(&rules, &Default::default()))
    }

    fn runtime_bytes(&self, package: &(String, String, String)) -> Result<Arc<Vec<u8>>, String> {
        let identity = package.clone();
        self.runtime
            .block_on(
                self.host.store.call(move |store| sylvia_app::runtime_warmup::read_runtime(store, &identity)),
            )
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "the fight has no such package".into())
    }

    /// Answer one of the page's commands, its arguments as the page sends them:
    /// `{"ok": true, "result"}` or `{"ok": false, "error": {"code", "message"}}`.
    pub fn call(&mut self, method: &str, raw: &Json) -> Json {
        let Self { runtime, host, reads, fight, response, answered, .. } = self;
        match runtime.block_on(command(host, reads, fight, (response, answered), method, raw)) {
            Ok(result) => json!({"ok": true, "result": result}),
            Err(error) => json!({"ok": false, "error": {"code": error.code, "message": error.message}}),
        }
    }
}

async fn command(
    host: &CommandHost,
    reads: &CampaignReads,
    fight: &Fight,
    (response, answered): (&mut Option<host::Response>, &mut usize),
    method: &str,
    raw: &Json,
) -> CodedResult<Json> {
    let refused = |message: &str| CodedError::new("unsupported", message);
    let params = page_params(method, raw).ok_or_else(|| refused("Command parameters must be an object."))?;
    if let Some(command) = PlayerCommand::parse(method) {
        return answer(host, command, &params).await;
    }
    match method {
        "session_history_page" => page_reads::history(host, reads, parse(&params)?).await,
        "display_changes" => {
            page_reads::display_changes(host, response.as_ref(), &field::<String>(&params, "campaign_id")?)
        }
        "submit_session_input" => {
            if response.is_some() {
                return Err(refused("A response is already running"));
            }
            *response = Some(host::begin(host, &params, *answered).await?);
            *answered += 1;
            Ok(json!({"running": true}))
        }
        // The page's worker asks for a response's next call itself, so the page can draw between
        // them: `{"running": true}`, or the submitted request's result.
        "response_step" => {
            let Some(running) = response.as_mut() else { return Err(refused("No response is running")) };
            let stepped = host::step(host, fight, running).await;
            if matches!(stepped, Ok(true)) {
                return Ok(json!({"running": true}));
            }
            let finished = match stepped {
                Ok(_) => host::finish(host, fight, running).await,
                Err(_) => host::complete(host, running).await,
            };
            *response = None;
            stepped?;
            finished
        }
        "fight_ending" => host::ending(host, fight, &field::<String>(&params, "campaign_id")?).await,
        _ => Err(refused("This needs the Sylvia desktop app.")),
    }
}
