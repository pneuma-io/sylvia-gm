//! The Campaign Interview's navigation and its independent Builder launch, the store half:
//! `sqlite_interview_navigation.navigate` with `SQLiteAuthorityStore.navigate_guided_campaign_draft`,
//! and `sqlite_builder_launch.launch_from_interview` with `start_interview_builder_chat`. The
//! application half is `sylvia_app::authority::guided`.
//!
//! Navigation saves a revisited question as a new Interview State, never as a changed answer:
//! the answers stay as they are, and only questions already reached (the navigation frontier)
//! can be revisited. A launch saves an independent Builder chat with a snapshot of the
//! Interview's answers and transcript, without suspending or changing the Interview.

use crate::authority_store::AuthorityStore;
use crate::error::{StoreError, StoreResult};
use crate::json_text::json_string;
use crate::rows::{named_rows, value_int, Named};
use crate::sessions::{append_message, insert_builder_chat, message_from_row, read_messages, read_session};
use rusqlite::{Connection, OptionalExtension};
use sylvia_base::hash::sha256_hex;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{owned_payload, GuidedCampaignDraft, GuidedCreationSubflow, WriterRole};
use sylvia_domain::session::{SessionMessage, SessionMessageKind, SessionStatus};

fn coded(kind: &'static str, message: &str) -> StoreError {
    StoreError::Coded(crate::error::authority_coded(kind, message))
}

fn rejected(message: &str) -> StoreError {
    crate::error::rejected(message, "command_rejected")
}

fn object(pairs: Vec<(&str, Json)>) -> JsonMap {
    pairs.into_iter().map(|(key, value)| (key.to_owned(), value)).collect()
}

/// The latest `campaign_interview_state` evidence, or `{}`.
fn interview_state(messages: &[SessionMessage]) -> JsonMap {
    messages
        .iter()
        .rev()
        .find(|message| {
            message.kind() == SessionMessageKind::Evidence
                && message.content().get("kind") == Some(&Json::from("campaign_interview_state"))
        })
        .map(|message| message.content().clone())
        .unwrap_or_default()
}

/// `value in mapping` (or in a sequence) for a JSON container, as Python's `in` reads it.
fn contains(container: Option<&Json>, key: &str) -> bool {
    match container {
        None => false,
        Some(Json::Object(map)) => map.contains_key(key),
        Some(Json::Array(items)) => items.iter().any(|item| item == &Json::from(key)),
        Some(Json::String(text)) => text.contains(key),
        Some(_) => false,
    }
}

/// One navigation request (`navigate`'s keyword arguments).
#[derive(Debug, Clone, Copy)]
pub struct NavigateDraft<'a> {
    pub operation_id: &'a str,
    pub campaign_id: &'a str,
    pub builder_session_id: &'a str,
    pub expected_construction_revision: i64,
    pub target_step: &'a str,
    pub steps: &'a [&'a str],
}

/// `sqlite_interview_navigation.navigate`: revisit a retained question without answering again
/// or skipping an unfinished one.
fn navigate(connection: &Connection, request: &NavigateDraft<'_>) -> StoreResult<GuidedCampaignDraft> {
    let session = read_session(connection, request.builder_session_id)?;
    let messages = read_messages(connection, request.builder_session_id)?;
    if session.campaign_id() != Some(request.campaign_id)
        || session.role() != WriterRole::Builder
        || session.fields().status != SessionStatus::Active
    {
        return Err(rejected("Campaign Interview session is unavailable"));
    }
    let navigation_request = object(vec![
        ("operation_id", request.operation_id.into()),
        ("campaign_id", request.campaign_id.into()),
        ("builder_session_id", request.builder_session_id.into()),
        ("expected_construction_revision", request.expected_construction_revision.into()),
        ("target_step", request.target_step.into()),
    ]);
    let message_id = format!("guided-navigation-{}", &sha256_hex(request.operation_id.as_bytes())[..24]);
    let revision = match messages.iter().find(|message| message.message_id() == message_id) {
        Some(replay) => {
            let same = replay
                .content()
                .get("navigation_request")
                .is_some_and(|saved| saved == &Json::Object(navigation_request.clone()));
            if !same {
                return Err(coded(
                    "IdempotencyConflict",
                    "Campaign Interview navigation identity does not match",
                ));
            }
            // `int(replay.content["construction_revision"])`.
            match replay.content().get("construction_revision") {
                Some(Json::Number(number)) if number.is_i64() => number.as_i64().expect("checked"),
                Some(Json::Bool(flag)) => i64::from(*flag),
                Some(_) => {
                    return Err(
                        sylvia_domain::DomainError::value("invalid literal for int() with base 10").into()
                    )
                }
                None => {
                    return Err(
                        sylvia_domain::DomainError::uncaught("KeyError", "'construction_revision'").into()
                    )
                }
            }
        }
        None => {
            let state = interview_state(&messages);
            if state.get("phase") != Some(&Json::from("draft"))
                || !state
                    .get("construction_revision")
                    .is_some_and(|revision| revision == &Json::from(request.expected_construction_revision))
                || !state.get("active_subflow").is_none_or(Json::is_null)
            {
                return Err(coded(
                    "StaleRevision",
                    "Campaign Interview changed; reopen it before changing steps",
                ));
            }
            let current_step = state.get("current_step").cloned().unwrap_or(Json::Null);
            let mut frontier =
                state.get("navigation_frontier").cloned().unwrap_or_else(|| current_step.clone());
            let index = |step: &Json| {
                step.as_str().and_then(|name| request.steps.iter().position(|item| *item == name))
            };
            // An accepted adaptive Builder result can advance the saved cursor too.
            if let (Some(current), Some(reached)) = (index(&current_step), index(&frontier)) {
                frontier = Json::from(request.steps[current.max(reached)]);
            }
            let target = request.steps.iter().position(|item| *item == request.target_step);
            let refused = match (index(&current_step), index(&frontier), target) {
                (Some(_), Some(reached), Some(target)) => {
                    target > reached
                        || (!contains(state.get("answers"), request.target_step)
                            && frontier.as_str() != Some(request.target_step))
                }
                _ => true,
            };
            if refused {
                return Err(rejected("Campaign Interview can only revisit its saved questions"));
            }
            let question = messages.iter().rev().find(|message| {
                message.kind() == SessionMessageKind::Talk
                    && message.content().get("interview_step") == Some(&Json::from(request.target_step))
            });
            let Some(question) = question else {
                return Err(rejected("The saved Campaign Interview question is unavailable"));
            };
            let revision = request.expected_construction_revision + 1;
            let mut content = state.clone();
            for (key, value) in [
                ("current_step", Json::from(request.target_step)),
                ("construction_revision", revision.into()),
                ("navigation_frontier", frontier),
                ("current_question_message_id", question.message_id().into()),
                ("last_operation_id", request.operation_id.into()),
                ("navigation_request", Json::Object(navigation_request)),
            ] {
                content.insert(key.to_owned(), value);
            }
            append_message(
                connection,
                request.builder_session_id,
                &message_id,
                SessionMessageKind::Evidence,
                &owned_payload(&Json::Object(content))?,
                None,
            )?;
            revision
        }
    };
    let resulting_revision: rusqlite::types::Value = connection
        .query_row("SELECT revision FROM campaigns WHERE campaign_id = ?", [request.campaign_id], |row| {
            row.get(0)
        })
        .optional()?
        .ok_or_else(|| {
            sylvia_domain::DomainError::uncaught("TypeError", "'NoneType' object is not subscriptable")
        })?;
    Ok(GuidedCampaignDraft {
        campaign_id: request.campaign_id.to_owned(),
        builder_session_id: request.builder_session_id.to_owned(),
        current_step: request.target_step.to_owned(),
        construction_revision: revision,
        resulting_revision: value_int(&resulting_revision).unwrap_or_default(),
        answer_message_id: None,
    })
}

/// One Builder launch from the Interview (`launch_from_interview`'s keyword arguments); the
/// child chat is the application's `SessionRecord` (campaign-less, Builder, the parent's
/// provider and model).
#[derive(Debug, Clone, Copy)]
pub struct InterviewLaunch<'a> {
    pub operation_id: &'a str,
    pub campaign_id: &'a str,
    pub parent_session_id: &'a str,
    pub expected_construction_revision: i64,
    pub purpose: &'a str,
    pub expected_step: &'a str,
    pub visible_answer: &'a str,
    pub child_session_id: &'a str,
    pub child_provider_id: &'a str,
    pub child_model_id: &'a str,
    pub references: Option<&'a JsonMap>,
    /// A structured No Ruleset Draft's Plan chat (#571): Builder writes the Plan into its own
    /// workspace, and the Interview takes it from there. Recorded in the launch evidence.
    pub no_ruleset_plan: bool,
    /// A one-prompt build of that Plan (#722): `{text, research}`, the player's prompt and
    /// whether Builder may research online. The prompt becomes the chat's first player message
    /// ([`ONE_PROMPT_MESSAGE_KIND`]), written with the launch, and `research` goes in the launch
    /// evidence. The launch request keeps the pair's digest, so a replay with a different prompt
    /// is refused.
    pub one_prompt: Option<&'a JsonMap>,
}

/// The `one_prompt` marker on a one-prompt Plan chat's first player message (#722): the message
/// the launch wrote, which Builder's start then answers.
pub const ONE_PROMPT_MESSAGE_KIND: &str = "one_prompt";

/// `sqlite_builder_launch.launch_from_interview`: capture a launch snapshot without suspending or
/// changing the Interview's answers.
fn launch_from_interview(
    connection: &Connection,
    launch: &InterviewLaunch<'_>,
) -> StoreResult<GuidedCreationSubflow> {
    let launch_message_id = format!("builder-launch-{}", &sha256_hex(launch.operation_id.as_bytes())[..24]);
    let launch_request = object(vec![
        ("operation_id", launch.operation_id.into()),
        ("campaign_id", launch.campaign_id.into()),
        ("parent_session_id", launch.parent_session_id.into()),
        ("session_id", launch.child_session_id.into()),
        ("construction_revision", launch.expected_construction_revision.into()),
        ("purpose", launch.purpose.into()),
        ("button_label", launch.visible_answer.into()),
    ]);
    let mut launch_request = launch_request;
    if let Some(one_prompt) = launch.one_prompt {
        let canonical = sylvia_base::json::dumps(
            &Json::Object(one_prompt.clone()),
            sylvia_base::json::Dump::DEFAULT.sorted(true).separators(",", ":").ascii(false),
        );
        launch_request.insert("one_prompt_sha256".into(), sha256_hex(canonical.as_bytes()).into());
    }
    let (columns, rows) = named_rows(
        connection,
        "SELECT * FROM standalone_builder_chat_messages WHERE message_id = ?",
        &[&launch_message_id],
    )?;
    if !rows.is_empty() {
        if rows.len() != 1 {
            return Err(coded("IdempotencyConflict", "Builder launch identity is ambiguous"));
        }
        let replay = message_from_row(&Named {
            columns: &columns,
            values: rows.into_iter().next().expect("one row"),
        })?;
        let same = replay
            .content()
            .get("launch_request")
            .is_some_and(|saved| saved == &Json::Object(launch_request.clone()));
        if !same {
            return Err(coded("IdempotencyConflict", "Builder launch identity payload does not match"));
        }
    } else {
        let parent = read_session(connection, launch.parent_session_id)?;
        let messages = read_messages(connection, launch.parent_session_id)?;
        let current = interview_state(&messages);
        if parent.campaign_id() != Some(launch.campaign_id)
            || parent.role() != WriterRole::Builder
            || current.get("phase") != Some(&Json::from("draft"))
            || current.get("current_step") != Some(&Json::from(launch.expected_step))
            || !current
                .get("construction_revision")
                .is_some_and(|revision| revision == &Json::from(launch.expected_construction_revision))
            || !current.get("active_subflow").is_none_or(Json::is_null)
        {
            return Err(coded("StaleRevision", "Campaign Interview cannot open this Builder chat"));
        }
        let mut selections = JsonMap::new();
        if let Some(Json::Object(answers)) = current.get("answers") {
            for (step, message_id) in answers {
                let wanted = message_id.as_str();
                // `{message.message_id: message ...}`: the last message with that identity.
                let message = messages.iter().rev().find(|message| Some(message.message_id()) == wanted);
                if let Some(message) = message.filter(|message| message.kind() == SessionMessageKind::User) {
                    let text =
                        message.content().get("text").map(json_string).transpose()?.unwrap_or_default();
                    let value = message
                        .content()
                        .get("interview_value")
                        .cloned()
                        .unwrap_or_else(|| Json::Object(JsonMap::new()));
                    selections.insert(
                        step.clone(),
                        Json::Object(object(vec![("text", text.into()), ("value", value)])),
                    );
                }
            }
        }
        let context_name = ["plan", "setting", "ruleset"]
            .iter()
            .find_map(|step| {
                let text = selections.get(*step)?.get("text")?.as_str()?;
                (!text.is_empty()).then(|| text.to_owned())
            })
            .unwrap_or_else(|| "New campaign".to_owned());
        let mut task_name = match launch.purpose {
            "ruleset" => "New ruleset",
            "setting" => "New setting",
            "plan" => "New campaign plan",
            "player_character" => "New character",
            "companion" => "New companion",
            other => {
                return Err(sylvia_domain::DomainError::uncaught("KeyError", format!("'{other}'")).into())
            }
        };
        if launch.purpose == "plan" && launch.expected_step == "participants" {
            task_name = "Complete required characters";
        }
        let existing = connection
            .query_row(
                "SELECT 1 FROM standalone_builder_chats WHERE session_id = ?",
                [launch.child_session_id],
                |_| Ok(()),
            )
            .optional()?;
        if existing.is_some() {
            return Err(coded("IdempotencyConflict", "Builder launch cannot reuse an existing chat"));
        }
        let display: String = format!("{task_name} \u{b7} {context_name}").chars().take(120).collect();
        insert_builder_chat(
            connection,
            launch.child_session_id,
            launch.child_provider_id,
            launch.child_model_id,
            sylvia_base::text::strip(&display),
        )?;
        let transcript: Vec<Json> = messages
            .iter()
            .filter(|message| matches!(message.kind(), SessionMessageKind::User | SessionMessageKind::Talk))
            .map(|message| {
                Json::Object(object(vec![
                    ("source_message_id", message.message_id().into()),
                    (
                        "role",
                        if message.kind() == SessionMessageKind::User { "user" } else { "assistant" }.into(),
                    ),
                    (
                        "content",
                        message.content().get("text").and_then(Json::as_str).unwrap_or_default().into(),
                    ),
                ]))
            })
            .collect();
        let mut content = object(vec![
            ("kind", "builder_launch_context".into()),
            ("purpose", launch.purpose.into()),
            ("interview_step", launch.expected_step.into()),
            ("launch_request", Json::Object(launch_request)),
            ("selections", Json::Object(selections)),
            ("references", launch.references.cloned().map(Json::Object).unwrap_or(Json::Null)),
            ("interview_transcript", Json::Array(transcript)),
        ]);
        if launch.no_ruleset_plan {
            content.insert("no_ruleset_plan".into(), Json::Bool(true));
        }
        let research =
            launch.one_prompt.map(|one_prompt| one_prompt.get("research") == Some(&Json::Bool(true)));
        if let Some(research) = research {
            content.insert("one_prompt".into(), Json::Object(object(vec![("research", research.into())])));
        }
        append_message(
            connection,
            launch.child_session_id,
            &launch_message_id,
            SessionMessageKind::Evidence,
            &owned_payload(&Json::Object(content))?,
            None,
        )?;
        if let Some(text) = launch.one_prompt.and_then(|one_prompt| one_prompt.get("text")) {
            // The player's prompt, as the chat's first player message (#722).
            let message = object(vec![("text", text.clone()), ("kind", ONE_PROMPT_MESSAGE_KIND.into())]);
            append_message(
                connection,
                launch.child_session_id,
                &format!("one-prompt-{}", &sha256_hex(launch.operation_id.as_bytes())[..24]),
                SessionMessageKind::User,
                &owned_payload(&Json::Object(message))?,
                None,
            )?;
        }
    }
    Ok(GuidedCreationSubflow {
        campaign_id: launch.campaign_id.to_owned(),
        parent_session_id: launch.parent_session_id.to_owned(),
        child_session_id: launch.child_session_id.to_owned(),
        purpose: launch.purpose.to_owned(),
        current_step: launch.expected_step.to_owned(),
        status: "independent".to_owned(),
        construction_revision: launch.expected_construction_revision,
    })
}

impl AuthorityStore {
    /// `SQLiteAuthorityStore.navigate_guided_campaign_draft`: an Interview cursor change with its
    /// original answers intact, in one immediate transaction.
    pub fn navigate_guided_campaign_draft(
        &self,
        request: &NavigateDraft<'_>,
    ) -> StoreResult<GuidedCampaignDraft> {
        self.in_immediate(|connection| {
            crate::verify::verify_exact_schema_identity(
                connection,
                Some(crate::schema::CAMPAIGN_SCHEMA_VERSION),
            )?;
            let result = navigate(connection, request)?;
            crate::stored::verify_stored_authority(connection)?;
            Ok(result)
        })
    }

    /// `SQLiteAuthorityStore.start_interview_builder_chat`: the saved chat and its launch
    /// snapshot in one immediate transaction.
    pub fn start_interview_builder_chat(
        &self,
        launch: &InterviewLaunch<'_>,
    ) -> StoreResult<GuidedCreationSubflow> {
        self.in_immediate(|connection| {
            crate::verify::verify_exact_schema_identity(
                connection,
                Some(crate::schema::CAMPAIGN_SCHEMA_VERSION),
            )?;
            let result = launch_from_interview(connection, launch)?;
            crate::stored::verify_stored_authority(connection)?;
            Ok(result)
        })
    }
}
