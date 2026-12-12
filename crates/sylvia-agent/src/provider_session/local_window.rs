//! The context window Sylvia asks Ollama to load a Game Master model with (D33).
//!
//! Ollama's native route takes `num_ctx` with every request (`sylvia_provider::ollama_native`).
//! The window is chosen once per session and kept: the player's own setting when there is one,
//! else sized from the session's first request, so the server loads the model once and never
//! reloads it mid-campaign. It is recorded as session evidence (`local_context_window`), so a
//! restart or a Retry asks for the same window. It changes only when a hard compaction shows the
//! campaign has outgrown it (doubled, up to the model's maximum), when the model would not load
//! with it (halved by the provider, never below what the session needs), or when the session's
//! model changes.

use crate::context_ledger::tools::deferred_definitions;
use crate::context_ledger::Deferral;
use std::collections::BTreeSet;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::session::{SessionMessage, SessionMessageKind};
use sylvia_provider::catalog::output_allowance;
use sylvia_provider::ollama_native::{grown_window, size_window, speaks_native, window_need};
use sylvia_provider::{Provider, ProviderRequest};

/// The evidence kind a session's window is recorded as.
pub const LOCAL_WINDOW_KIND: &str = "local_context_window";

/// The sources a window can have.
pub const PLAYER_OVERRIDE: &str = "player_override";
pub const SYLVIA_SIZED: &str = "sylvia_sized";
pub const GROWN: &str = "grown_after_compaction";
pub const REDUCED: &str = "reduced_after_load_failure";

/// The session's latest recorded window for this model.
struct Recorded {
    window: i64,
    source: String,
    /// The smallest window the model failed to load with, carried by every later record.
    failed_at: Option<i64>,
}

fn recorded(history: &[SessionMessage], model_id: &str) -> Option<Recorded> {
    history.iter().rev().find_map(|message| {
        if message.kind() != SessionMessageKind::Evidence {
            return None;
        }
        let content = message.content();
        if content.get("kind").and_then(Json::as_str) != Some(LOCAL_WINDOW_KIND) {
            return None;
        }
        // A record for another model is from before a model switch: this one is sized anew.
        if content.get("model_id").and_then(Json::as_str) != Some(model_id) {
            return Some(None);
        }
        let window = content.get("window").and_then(Json::as_i64)?;
        let source = content.get("source").and_then(Json::as_str).unwrap_or(SYLVIA_SIZED).to_owned();
        let failed_at = content.get("failed_at").and_then(Json::as_i64);
        Some(Some(Recorded { window, source, failed_at }))
    })?
}

/// The tokens `request` needs with its reply, as the fit check estimates them.
fn request_need(provider: &dyn Provider, request: &ProviderRequest) -> Option<i64> {
    let model = provider.model_info()?;
    let neutral = serde_json::json!({
        "messages": request.messages,
        "tools": request.tools.clone().unwrap_or_default(),
    });
    let tokens = sylvia_provider::token_estimate::token_estimator(provider).estimate(&neutral, Some(model));
    Some(window_need(tokens, output_allowance(model, false).unwrap_or(0)))
}

/// The window the ledger's room rule weighs on the native route: the player's setting, else the
/// session's recorded window, else the one its first request would be sized to with the loader's
/// declared surface, the smallest tool list it can send. A whole catalog that fits under the
/// rule's share of that window also fits the larger window the session is then sized to with it,
/// and the record makes every reopen decide alike.
pub fn room_window(
    provider: &dyn Provider,
    history: &[SessionMessage],
    messages: &[Json],
    fixed: &[JsonMap],
    core: &BTreeSet<String>,
) -> Option<i64> {
    let model = provider.model_info()?;
    let figures = model.context_figures();
    let max = figures.requested_context_max.or(model.declared_context_window).filter(|&max| max > 0);
    if let Some(configured) = model.configured_context_window.filter(|&window| window > 0) {
        return Some(max.map_or(configured, |max| configured.min(max)));
    }
    if let Some(record) = recorded(history, &model.id) {
        return Some(record.window);
    }
    let surface = deferred_definitions(fixed, core, Deferral::Loader);
    let request = ProviderRequest {
        messages: messages.to_vec(),
        tools: Some(surface.into_iter().map(Json::Object).collect()),
        stream: true,
        timeout: 0.0,
        options: JsonMap::new(),
    };
    Some(size_window(request_need(provider, &request)?, max))
}

/// Before a round: put the session's window on the provider, choosing it if the session has
/// none. Returns the evidence to save before the request leaves when the window is new or
/// changed (`record_id` names it).
pub fn choose(
    provider: &dyn Provider,
    history: &[SessionMessage],
    request: &ProviderRequest,
    record_id: String,
) -> Option<JsonMap> {
    let model = provider.model_info()?;
    if !speaks_native(model) {
        return None;
    }
    let live = model.live.clone()?;
    let figures = live.get();
    let max = figures.requested_context_max.or(model.declared_context_window).filter(|&max| max > 0);
    let need = request_need(provider, request);
    let cap = |window: i64| max.map_or(window, |max| window.min(max));
    let previous = recorded(history, &model.id);
    // The smallest window that failed to load, from this process or the session's record, so a
    // restart still never grows back to it.
    let failed_at =
        match (figures.requested_context_failed_at, previous.as_ref().and_then(|record| record.failed_at)) {
            (Some(live), Some(saved)) => Some(live.min(saved)),
            (live, saved) => live.or(saved),
        };
    let (window, source) = match (model.configured_context_window.filter(|&window| window > 0), &previous) {
        // The player's own setting wins, up to the model's maximum.
        (Some(configured), _) => (cap(configured), PLAYER_OVERRIDE.to_owned()),
        (None, Some(record)) => {
            // A change the provider or the last round made since the record (a load failure's
            // halving, a compaction's growth) is this session's window now.
            match (figures.requested_context_window, figures.requested_context_source.as_str()) {
                (Some(current), REDUCED) if current < record.window => (current, REDUCED.to_owned()),
                (Some(current), GROWN) if current > record.window => (current, GROWN.to_owned()),
                _ => (record.window, record.source.clone()),
            }
        }
        // A new session, a resumed one from before Sylvia set the window, or a new model.
        (None, None) => (size_window(need?, max), SYLVIA_SIZED.to_owned()),
    };
    let floor = need.map_or(window, |need| need.min(window));
    live.update(|figures| {
        figures.requested_context_window = Some(window);
        figures.requested_context_source = source.clone();
        figures.requested_context_floor = Some(floor);
        figures.context_window = Some(window);
        figures.context_window_source = source.clone();
        figures.requested_context_failed_at = failed_at;
    });
    if previous.as_ref().is_some_and(|record| record.window == window && record.source == source) {
        return None;
    }
    let mut record = JsonMap::new();
    record.insert("kind".into(), LOCAL_WINDOW_KIND.into());
    record.insert("record_id".into(), record_id.into());
    record.insert("model_id".into(), model.id.as_str().into());
    record.insert("window".into(), window.into());
    record.insert("source".into(), source.into());
    record.insert("need".into(), need.map_or(Json::Null, Json::from));
    record.insert("max".into(), max.map_or(Json::Null, Json::from));
    record.insert("failed_at".into(), failed_at.map_or(Json::Null, Json::from));
    Some(record)
}

/// After a round whose compaction dropped more than half the history: double the window, in
/// whole steps, up to the model's maximum and below any window the model failed to load with
/// (`grown_window`). The next round records it. With no room to grow, compaction keeps working
/// within the window the session has.
pub fn grow(provider: &dyn Provider) {
    let Some(model) = provider.model_info() else { return };
    if !speaks_native(model) || model.configured_context_window.is_some_and(|window| window > 0) {
        return;
    }
    let Some(live) = model.live.clone() else { return };
    let figures = live.get();
    let Some(window) = figures.requested_context_window else { return };
    let max = figures.requested_context_max.or(model.declared_context_window).filter(|&max| max > 0);
    let Some(grown) = grown_window(window, max, figures.requested_context_failed_at) else { return };
    live.update(|figures| {
        figures.requested_context_window = Some(grown);
        figures.requested_context_source = GROWN.into();
        figures.context_window = Some(grown);
        figures.context_window_source = GROWN.into();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use sylvia_provider::hooks::HookManager;
    use sylvia_provider::types::{ModelInfo, ProviderResponse};
    use sylvia_provider::{BoxFuture, ChunkStream, ProviderResult};

    struct Fake {
        model: ModelInfo,
        hooks: HookManager,
    }

    impl Provider for Fake {
        fn model_info(&self) -> Option<&ModelInfo> {
            Some(&self.model)
        }
        fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
            Box::pin(async { Ok(ProviderResponse::default()) })
        }
        fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
            Box::pin(futures_util::stream::empty())
        }
        fn close(&self) -> BoxFuture<'_, ()> {
            Box::pin(async {})
        }
        fn hooks(&self) -> Option<&HookManager> {
            Some(&self.hooks)
        }
    }

    fn ollama(id: &str, configured: Option<i64>) -> Fake {
        declaring(id, Some(262_144), configured)
    }

    fn declaring(id: &str, declared: Option<i64>, configured: Option<i64>) -> Fake {
        let mut model = ModelInfo::new(id, "qwen3", "Ollama", "ollama", "local");
        model.declared_context_window = declared;
        model.configured_context_window = configured;
        model.max_output_tokens = Some(4_096);
        let mut model = model.post_init();
        model.share_live_context();
        Fake { model, hooks: HookManager::new() }
    }

    /// An opening of about `tokens` tokens before any usage report (three bytes per token).
    fn opening(tokens: usize) -> ProviderRequest {
        ProviderRequest {
            messages: vec![json!({"role": "system", "content": "w".repeat(tokens * 3)})],
            tools: None,
            stream: true,
            timeout: 60.0,
            options: JsonMap::new(),
        }
    }

    fn evidence(record: &JsonMap, sequence: i64) -> SessionMessage {
        SessionMessage::new(
            "session-dm-1",
            sequence,
            format!("local-window-{sequence}"),
            SessionMessageKind::Evidence,
            &Json::Object(record.clone()),
            None,
        )
        .unwrap()
    }

    fn window(provider: &Fake) -> (Option<i64>, String) {
        let figures = provider.model.context_figures();
        (figures.requested_context_window, figures.requested_context_source)
    }

    #[test]
    fn a_session_is_sized_once_and_keeps_its_window() {
        let provider = ollama("ollama/qwen3:4b", None);
        // About 23,950 tokens and a 4,096-token reply: need 31,166, sized to 49,152.
        let record =
            choose(&provider, &[], &opening(23_900), "a".repeat(32)).expect("a new window is recorded");
        assert_eq!(record["window"], 49_152);
        assert_eq!(record["source"], SYLVIA_SIZED);
        assert_eq!(window(&provider), (Some(49_152), SYLVIA_SIZED.to_owned()));
        assert_eq!(provider.model.context_figures().context_window, Some(49_152));
        // Later rounds, a Retry and a restart read the record: same window, nothing new to save,
        // whatever the request now measures.
        let history = vec![evidence(&record, 1)];
        assert!(choose(&provider, &history, &opening(40_000), "b".repeat(32)).is_none());
        assert_eq!(window(&provider), (Some(49_152), SYLVIA_SIZED.to_owned()));
        let restarted = ollama("ollama/qwen3:4b", None);
        assert!(choose(&restarted, &history, &opening(1_000), "c".repeat(32)).is_none());
        assert_eq!(window(&restarted).0, Some(49_152));
    }

    #[test]
    fn the_players_setting_wins_up_to_the_models_maximum() {
        let provider = ollama("ollama/qwen3:4b", Some(40_000));
        let record = choose(&provider, &[], &opening(23_900), "a".repeat(32)).unwrap();
        assert_eq!(
            (record["window"].clone(), record["source"].clone()),
            (json!(40_000), json!(PLAYER_OVERRIDE))
        );
        let huge = ollama("ollama/qwen3:4b", Some(1_000_000));
        assert_eq!(choose(&huge, &[], &opening(100), "a".repeat(32)).unwrap()["window"], 262_144);
    }

    /// A zero setting or a zero maximum is unset: the room rule never weighs a window of nothing.
    #[test]
    fn the_room_window_reads_a_zero_setting_or_maximum_as_unset() {
        let room = |declared, configured| {
            let provider = declaring("ollama/qwen3:4b", declared, configured);
            let messages = [json!({"role": "system", "content": "w".repeat(3_000)})];
            room_window(&provider, &[], &messages, &[], &BTreeSet::new())
        };
        assert_eq!(room(Some(0), Some(40_000)), Some(40_000));
        assert_eq!(room(Some(262_144), Some(40_000)), Some(40_000));
        assert_eq!(room(Some(20_000), Some(40_000)), Some(20_000));
        let sized = room(Some(262_144), None);
        assert!(sized.is_some_and(|window| window >= 32_768), "{sized:?}");
        assert_eq!(room(Some(262_144), Some(0)), sized);
    }

    #[test]
    fn a_new_model_is_sized_anew() {
        let first = ollama("ollama/qwen3:4b", None);
        let record = choose(&first, &[], &opening(23_900), "a".repeat(32)).unwrap();
        let switched = ollama("ollama/qwen3:14b", None);
        let resized = choose(&switched, &[evidence(&record, 1)], &opening(1_000), "b".repeat(32)).unwrap();
        assert_eq!(
            (resized["window"].clone(), resized["model_id"].clone()),
            (json!(32_768), json!("ollama/qwen3:14b"))
        );
    }

    #[test]
    fn a_reduction_or_growth_since_the_record_is_recorded() {
        let provider = ollama("ollama/qwen3:4b", None);
        let record = choose(&provider, &[], &opening(23_900), "a".repeat(32)).unwrap();
        let history = vec![evidence(&record, 1)];
        // The provider halved the window after a load failure.
        provider.model.live.as_ref().unwrap().update(|figures| {
            figures.requested_context_window = Some(31_166);
            figures.requested_context_source = REDUCED.into();
            figures.requested_context_failed_at = Some(49_152);
        });
        let reduced = choose(&provider, &history, &opening(23_900), "b".repeat(32)).unwrap();
        assert_eq!((reduced["window"].clone(), reduced["source"].clone()), (json!(31_166), json!(REDUCED)));
        assert_eq!(reduced["failed_at"], 49_152);
        // A hard compaction doubles it in whole steps, but below the size that failed to load:
        // 62,332 would fail again, so it grows to 40,960, and the next round records that.
        let history = vec![evidence(&record, 1), evidence(&reduced, 2)];
        grow(&provider);
        assert_eq!(window(&provider), (Some(40_960), GROWN.to_owned()));
        let grown = choose(&provider, &history, &opening(23_900), "c".repeat(32)).unwrap();
        assert_eq!((grown["window"].clone(), grown["source"].clone()), (json!(40_960), json!(GROWN)));
        assert_eq!(grown["failed_at"], 49_152);
        // No room left below the failed size: the window stays, and compaction works within it.
        grow(&provider);
        assert_eq!(window(&provider).0, Some(40_960));
        // After a restart the record still holds the failed size, so growth stays below it.
        let restarted = ollama("ollama/qwen3:4b", None);
        let history = vec![evidence(&record, 1), evidence(&reduced, 2), evidence(&grown, 3)];
        assert!(choose(&restarted, &history, &opening(23_900), "d".repeat(32)).is_none());
        grow(&restarted);
        assert_eq!(window(&restarted).0, Some(40_960));
        // Without a failure, growth is a whole step: 49,152 doubles to 98,304.
        let fresh = ollama("ollama/qwen3:4b", None);
        choose(&fresh, &[], &opening(23_900), "e".repeat(32)).unwrap();
        grow(&fresh);
        assert_eq!(window(&fresh).0, Some(98_304));
    }

    /// A catalog of `count` mechanics (about 1.5 KB each) and one application tool.
    fn catalog(count: usize) -> (Vec<JsonMap>, BTreeSet<String>) {
        let tool = |name: String, size: usize| {
            json!({"type": "function", "function": {"name": name, "description": "d".repeat(size),
                   "parameters": {"type": "object", "properties": {}}}})
            .as_object()
            .cloned()
            .unwrap()
        };
        let mut fixed = vec![tool("sylvia_read_campaign".into(), 200)];
        fixed.extend((0..count).map(|index| tool(format!("srd_mechanic_{index}"), 1_500)));
        (fixed, BTreeSet::from(["sylvia_read_campaign".to_owned()]))
    }

    /// The ledger's room rule weighs the window the session will ask Ollama for, not the model's
    /// maximum: a 262,144-token model sized to 32,768 for its opening gets the loader for a
    /// catalog of ~20k tokens, where its maximum would have sent the whole catalog.
    #[test]
    fn the_room_rule_weighs_the_sessions_window() {
        use crate::provider_session::ledger_route::{room_needs_loader, room_window};
        let provider = ollama("ollama/qwen3:4b", None);
        let (fixed, core) = catalog(40);
        let messages = vec![json!({"role": "system", "content": "w".repeat(3_000)})];
        // By the model's maximum the whole catalog fits under the rule's share: the old order.
        assert!(!room_needs_loader(&fixed, &core, Some(&provider.model), Some(262_144)));
        // By the window the session is sized to: the loader.
        let window = room_window(&provider, &[], &messages, &fixed, &core);
        assert_eq!(window, Some(32_768));
        assert!(room_needs_loader(&fixed, &core, Some(&provider.model), window));
        // A reopened session weighs its recorded window, so it decides alike.
        let record = choose(&provider, &[], &opening(1_000), "a".repeat(32)).unwrap();
        assert_eq!(room_window(&provider, &[evidence(&record, 1)], &messages, &fixed, &core), Some(32_768));
        // The player's own window is what the session asks for.
        let configured = ollama("ollama/qwen3:4b", Some(240_000));
        assert_eq!(room_window(&configured, &[], &messages, &fixed, &core), Some(240_000));
        assert!(!room_needs_loader(&fixed, &core, Some(&configured.model), Some(240_000)));
    }

    #[test]
    fn other_routes_are_left_alone() {
        let mut model =
            ModelInfo::new("lm_studio/qwen3", "qwen3", "LM Studio", "lm_studio", "local").post_init();
        model.share_live_context();
        let provider = Fake { model, hooks: HookManager::new() };
        assert!(choose(&provider, &[], &opening(1_000), "a".repeat(32)).is_none());
        assert_eq!(window(&provider).0, None);
    }
}
