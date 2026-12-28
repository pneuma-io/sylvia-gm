//! What every part of the check shares: the campaign's fixed identities, the store, a Game
//! Master call through the owner, and the snapshot reads.

use serde_json::{json, Value as J};
use std::path::{Path, PathBuf};
use sylvia_app::authority::actions::{
    execute_action, resolve_mechanics_choice, ActionError, ActionExecution,
};
use sylvia_app::authority::actor_decisions::{actor_decision_command, actor_decision_request};
use sylvia_app::authority::snapshots;
use sylvia_app::package_runtime::load_bounded_runtime_yaml;
use sylvia_base::yaml::Data;
use sylvia_base::JsonMap;
use sylvia_domain::authority::{ActionCommand, ActionStatus, ResolveMechanicsChoiceCommand, WriterRole};
use sylvia_domain::package_archive::admit_package_archive;
use sylvia_domain::package_library::ParticipantArtifactDeclaration;
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

pub const CAMPAIGN: &str = "try-campaign";
pub const OWNER: &str = "try-owner";
pub const SESSION: &str = "try-session";
pub const TURN: &str = "scenario-turn-0";
/// The harness's own creature identities.
pub const HERO: &str = "hero";
pub const ALLY: &str = "ally";
pub const ENEMY: &str = "enemy-1";

pub fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn read_json(path: &Path) -> Result<J, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("reading {}: {error}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("parsing {}: {error}", path.display()))
}

pub fn message(error: &ActionError) -> String {
    match error {
        ActionError::Domain(error) => error.message().to_owned(),
        ActionError::Store(error) => error.to_string(),
    }
}

pub async fn open(path: &Path) -> (StoreHandle, StoreThread) {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None))
    })
    .await
    .expect("the store opener ran")
    .expect("the store opened")
}

pub async fn close(store: StoreHandle, thread: StoreThread) {
    drop(store);
    let _ = tokio::task::spawn_blocking(move || thread.join()).await;
}

/// The campaign's revision and state, from its head (not its whole history, which grows with
/// every action).
pub async fn state(store: &StoreHandle) -> (i64, JsonMap) {
    let head = snapshots::campaign_head(store, CAMPAIGN).await.expect("the campaign has a head");
    (head.state.revision, head.state.state)
}

pub async fn revision(store: &StoreHandle) -> i64 {
    state(store).await.0
}

/// A value at a dotted path inside one state key of the package (`{package}.{key}`).
pub fn package_value<'a>(state: &'a JsonMap, package: &str, key: &str) -> Option<&'a J> {
    state.get(&format!("{package}.{key}"))
}

/// Walks `path` (object keys and array indices) into `value`.
pub fn at<'a>(value: &'a J, path: &[J]) -> Option<&'a J> {
    path.iter().try_fold(value, |current, step| match step {
        J::String(key) => current.get(key.as_str()),
        J::Number(index) => current.get(usize::try_from(index.as_u64()?).ok()?),
        _ => None,
    })
}

/// What a Game Master call came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GmCall {
    Committed,
    Refused(String),
}

/// One Game Master call through the owner, as the GM's tool call reaches it.
pub async fn gm_call(
    store: &StoreHandle,
    sequence: &mut usize,
    package: &str,
    tool: &str,
    parameters: &J,
) -> GmCall {
    *sequence += 1;
    let command = ActionCommand {
        campaign_id: CAMPAIGN.into(),
        action_id: format!("gm-{sequence}"),
        idempotency_key: format!("gm-key-{sequence}"),
        owner_id: OWNER.into(),
        writer: WriterRole::Dm,
        expected_revision: revision(store).await,
        turn_id: TURN.into(),
        package_id: package.into(),
        tool_name: tool.into(),
        parameters: parameters.as_object().cloned().unwrap_or_default(),
        initiating_session_id: None,
    };
    run_command(store, &command, &format!("gm-resolution-{sequence}")).await
}

/// One command through the owner, each choice the engine asks answered with its first option.
pub async fn run_command(store: &StoreHandle, command: &ActionCommand, tag: &str) -> GmCall {
    let mut execution = execute_action(store, OWNER, command).await;
    for answer in 0..32 {
        match execution {
            Ok(ActionExecution::Receipt(receipt)) if receipt.status == ActionStatus::Committed => {
                return GmCall::Committed
            }
            Ok(ActionExecution::Receipt(receipt)) => {
                return GmCall::Refused(format!("not committed: {}", J::Object(receipt.result)))
            }
            Err(error) => return GmCall::Refused(message(&error)),
            Ok(ActionExecution::AwaitingChoice(awaiting)) => {
                let Some(option) = awaiting.choice.options.first() else {
                    return GmCall::Refused("a choice with no option".into());
                };
                let resolution = ResolveMechanicsChoiceCommand {
                    campaign_id: CAMPAIGN.into(),
                    action_id: awaiting.action_id.clone(),
                    resolution_id: format!("{tag}-{answer}"),
                    owner_id: OWNER.into(),
                    expected_revision: revision(store).await,
                    choice_id: awaiting.choice.choice_id.clone(),
                    option_id: option.option_id.clone(),
                    session_id: None,
                    choice_sequence: awaiting.choice_sequence,
                };
                execution = resolve_mechanics_choice(store, OWNER, &resolution).await;
            }
        }
    }
    GmCall::Refused("more than 32 choices".into())
}

/// Answers every pending mechanics choice with its first option, as a player would to get on.
pub async fn answer_pending(store: &StoreHandle, tag: &str) -> Result<usize, String> {
    for answer in 0..16 {
        let pending = store
            .call(|store| store.pending_mechanics_action(CAMPAIGN))
            .await
            .map_err(|error| format!("reading the pending choice: {error}"))?;
        let Some(pending) = pending else { return Ok(answer) };
        let option = pending.choice.options.first().ok_or("a pending choice with no option")?;
        let command = ResolveMechanicsChoiceCommand {
            campaign_id: CAMPAIGN.into(),
            action_id: pending.action_id.clone(),
            resolution_id: format!("{tag}-{answer}"),
            owner_id: OWNER.into(),
            expected_revision: revision(store).await,
            choice_id: pending.choice.choice_id.clone(),
            option_id: option.option_id.clone(),
            session_id: Some(SESSION.into()),
            choice_sequence: i64::try_from(pending.prior_answers.len()).unwrap_or(i64::MAX),
        };
        resolve_mechanics_choice(store, OWNER, &command)
            .await
            .map_err(|error| format!("answering the pending choice: {}", message(&error)))?;
    }
    Err("more than 16 pending choices".into())
}

/// Whole-string `{name}` placeholders in `template`, replaced by `values`; anything else is kept.
pub fn fill(template: &J, values: &JsonMap) -> J {
    match template {
        J::String(text) if text.len() > 2 && text.starts_with('{') && text.ends_with('}') => {
            values.get(&text[1..text.len() - 1]).cloned().unwrap_or_else(|| template.clone())
        }
        J::Array(items) => J::Array(items.iter().map(|item| fill(item, values)).collect()),
        J::Object(map) => {
            J::Object(map.iter().map(|(key, value)| (key.clone(), fill(value, values))).collect())
        }
        other => other.clone(),
    }
}

/// `{name: value, ...}` from pairs, for [`fill`].
pub fn values<const N: usize>(pairs: [(&str, J); N]) -> JsonMap {
    pairs.into_iter().map(|(key, value)| (key.to_owned(), value)).collect()
}

/// A runtime value as JSON (keys as text; bytes and dates have no JSON form here).
fn data_json(data: &Data) -> J {
    match data {
        Data::None | Data::Bytes(_) | Data::Date(_) | Data::DateTime(_) => J::Null,
        Data::Bool(value) => J::Bool(*value),
        Data::Int(value) => J::from(*value),
        Data::Float(value) => serde_json::Number::from_f64(*value).map_or(J::Null, J::Number),
        Data::Str(text) => J::String(text.clone()),
        Data::List(items) | Data::Tuple(items) | Data::Set(items) => {
            J::Array(items.iter().map(data_json).collect())
        }
        Data::Dict(pairs) => J::Object(
            pairs
                .iter()
                .map(|(key, value)| {
                    let key = match key {
                        Data::Str(text) => text.clone(),
                        other => data_json(other).to_string(),
                    };
                    (key, data_json(value))
                })
                .collect(),
        ),
    }
}

/// The participant kinds the package's manifest declares, from the archive the check was given.
pub fn participant_artifacts(archive: &[u8], package: &str) -> Result<Option<J>, String> {
    let admitted = admit_package_archive(archive).map_err(|error| error.message().to_owned())?;
    let Some(manifest) = admitted.manifests.iter().find(|manifest| manifest.package_id == package) else {
        return Ok(None);
    };
    Ok(Some(J::Array(
        manifest
            .participant_artifacts
            .iter()
            .map(|artifact| {
                serde_json::json!({
                    "kind": artifact.kind,
                    "schema_id": artifact.schema_id,
                    "schema": artifact.schema,
                    "entity_state_schema": artifact.entity_state_schema,
                    "initial_state_calculations": artifact.initial_state_calculations,
                    "initial_state_validation": artifact.initial_state_validation,
                })
            })
            .collect(),
    )))
}

/// What the package's character rules load from.
pub struct CharacterRules {
    /// The runtime file's bytes (the YAML with the runtime header).
    pub runtime: Vec<u8>,
    pub participants: Vec<ParticipantArtifactDeclaration>,
    /// A campaign's state, as the package's own example of it gives it; empty when it has none.
    pub campaign: J,
}

/// What the package's character rules load from, read from the archive the check was given.
pub fn character_rules(archive: &[u8], package: &str) -> Result<Option<CharacterRules>, String> {
    let admitted = admit_package_archive(archive).map_err(|error| error.message().to_owned())?;
    let Some(index) = admitted.manifests.iter().position(|manifest| manifest.package_id == package) else {
        return Ok(None);
    };
    for file in
        admitted.files.iter().filter(|file| file.manifest == index && file.file.path().ends_with(".yaml"))
    {
        let bytes = admitted.read_file(file).map_err(|error| error.message().to_owned())?;
        let Ok(Data::Dict(pairs)) = load_bounded_runtime_yaml(&bytes) else { continue };
        if pairs.iter().any(|(key, _)| matches!(key, Data::Str(name) if name == RUNTIME_HEADER)) {
            let manifest = &admitted.manifests[index];
            let campaign = manifest.state_schemas.iter().find(|schema| schema.key == CAMPAIGN_STATE);
            return Ok(Some(CharacterRules {
                runtime: bytes,
                participants: manifest.participant_artifacts.clone(),
                campaign: campaign.and_then(|schema| schema.example.clone()).unwrap_or_else(|| json!({})),
            }));
        }
    }
    Ok(None)
}

/// The state key whose content the character rules read as `campaign`.
const CAMPAIGN_STATE: &str = "state";

/// The key every runtime file starts with.
const RUNTIME_HEADER: &str = "sylvia_gm_runtime";

/// One top-level part of the package's runtime (`model_decision_boundary`, say), read from the
/// archive the check was given.
pub fn runtime_part(archive: &[u8], package: &str, part: &str) -> Result<Option<J>, String> {
    let admitted = admit_package_archive(archive).map_err(|error| error.message().to_owned())?;
    let Some(index) = admitted.manifests.iter().position(|manifest| manifest.package_id == package) else {
        return Ok(None);
    };
    for file in
        admitted.files.iter().filter(|file| file.manifest == index && file.file.path().ends_with(".yaml"))
    {
        let bytes = admitted.read_file(file).map_err(|error| error.message().to_owned())?;
        let Ok(Data::Dict(pairs)) = load_bounded_runtime_yaml(&bytes) else { continue };
        if let Some((_, value)) = pairs.iter().find(|(key, _)| matches!(key, Data::Str(name) if name == part))
        {
            return Ok(Some(data_json(value)));
        }
    }
    Ok(None)
}

/// One decision of a participant the host decides for in its own isolated context (a seat the
/// player doesn't control), made as the host makes it: the owner's request, one offered choice
/// (the first), the owner's command. `Ok(false)` when no such participant is waiting.
pub async fn seat_decision(store: &StoreHandle) -> Result<bool, String> {
    let request = actor_decision_request(store, CAMPAIGN, TURN)
        .await
        .map_err(|error| format!("reading the waiting participant: {}", message(&error)))?;
    let Some(request) = request else { return Ok(false) };
    let first = request.actions.first().ok_or("the waiting participant is offered nothing")?;
    let command = actor_decision_command(store, &request, &first.identity, SESSION, OWNER, None, None)
        .await
        .map_err(|error| format!("the participant's choice: {}", message(&error)))?;
    match run_command(store, &command, &format!("seat-{}", request.decision_id)).await {
        GmCall::Committed => Ok(true),
        GmCall::Refused(reason) => Err(format!("the participant's offered choice was refused: {reason}")),
    }
}
