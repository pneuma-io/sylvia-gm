//! The Campaign Interview's Creation Subflow, the store half: `SQLiteAuthorityStore.
//! start_guided_creation_subflow` and `return_guided_creation_subflow`. The application half is
//! `sylvia_app::authority::guided`.
//!
//! Starting suspends the current Interview question and opens a linked Builder session in the
//! campaign; returning resumes the question, references (never copies) the child's validated
//! result when the player uses it, and completes the child.

use crate::authority_store::AuthorityStore;
use crate::error::{StoreError, StoreResult};
use crate::rows::{named_rows, Named};
use crate::sessions::{
    append_message, insert_session, message_from_row, read_messages, read_session, update_session_status,
};
use rusqlite::Connection;
use sylvia_base::hash::sha256_hex;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{owned_payload, GuidedCreationSubflow, WriterRole};
use sylvia_domain::pyops::{py_eq, py_str};
use sylvia_domain::session::{SessionMessage, SessionMessageKind, SessionRecord, SessionStatus};

fn coded(kind: &'static str, message: &str) -> StoreError {
    StoreError::Coded(crate::error::authority_coded(kind, message))
}

fn rejected(message: &str, code: &str) -> StoreError {
    crate::error::rejected(message, code)
}

fn object(pairs: Vec<(&str, Json)>) -> JsonMap {
    pairs.into_iter().map(|(key, value)| (key.to_owned(), value)).collect()
}

/// `{**state, key: value, ...}`: existing keys keep their place, new ones follow.
fn merged(mut state: JsonMap, changes: Vec<(&str, Json)>) -> JsonMap {
    for (key, value) in changes {
        state.insert(key.to_owned(), value);
    }
    state
}

fn suffix(operation_id: &str) -> String {
    sha256_hex(operation_id.as_bytes())[..24].to_owned()
}

/// The parent's message `message_id`, as `SELECT * ... WHERE session_id = ? AND message_id = ?`.
fn parent_message(
    connection: &Connection,
    session_id: &str,
    message_id: &str,
) -> StoreResult<Option<SessionMessage>> {
    let (columns, rows) = named_rows(
        connection,
        "SELECT * FROM agent_session_messages WHERE session_id = ? AND message_id = ?",
        &[&session_id, &message_id],
    )?;
    rows.into_iter().next().map(|values| message_from_row(&Named { columns: &columns, values })).transpose()
}

/// The latest `campaign_interview_state` evidence.
fn interview_state(messages: &[SessionMessage]) -> Option<&SessionMessage> {
    messages.iter().rev().find(|message| {
        message.kind() == SessionMessageKind::Evidence
            && message.content().get("kind") == Some(&Json::from("campaign_interview_state"))
    })
}

/// `int(value)` of a saved revision (`.get(key, 0)`).
fn revision_of(content: &JsonMap) -> StoreResult<i64> {
    match content.get("construction_revision") {
        None => Ok(0),
        Some(Json::Number(number)) if number.is_i64() => Ok(number.as_i64().expect("checked")),
        Some(Json::Bool(flag)) => Ok(i64::from(*flag)),
        Some(_) => Err(sylvia_domain::DomainError::value("invalid literal for int() with base 10").into()),
    }
}

fn same(value: Option<&Json>, wanted: &Json) -> bool {
    value.is_some_and(|value| py_eq(value, wanted))
}

/// `start_guided_creation_subflow`'s keyword arguments, with the child session the
/// application built.
#[derive(Debug, Clone, Copy)]
pub struct SubflowStart<'a> {
    pub operation_id: &'a str,
    pub campaign_id: &'a str,
    pub parent_session_id: &'a str,
    pub expected_construction_revision: i64,
    pub purpose: &'a str,
    pub expected_step: &'a str,
    pub visible_answer: &'a str,
    pub child_session: &'a SessionRecord,
    pub trigger_message_id: Option<&'a str>,
}

/// `return_guided_creation_subflow`'s keyword arguments.
#[derive(Debug, Clone, Copy)]
pub struct SubflowReturn<'a> {
    pub operation_id: &'a str,
    pub campaign_id: &'a str,
    pub parent_session_id: &'a str,
    pub child_session_id: &'a str,
    pub expected_construction_revision: i64,
    pub use_result: bool,
    pub guided_steps: &'a [&'a str],
    /// `guided_questions`: each step's question.
    pub guided_questions: &'a [(&'a str, &'a str)],
    /// `next_steps_after_created_result`.
    pub next_steps: &'a [(&'a str, &'a str)],
}

/// The result, and whether anything was written (a replay writes nothing, and Python returns it
/// before verifying the stored authority).
fn start(connection: &Connection, start: &SubflowStart<'_>) -> StoreResult<(GuidedCreationSubflow, bool)> {
    let suffix = suffix(start.operation_id);
    let generated_trigger = format!("subflow-trigger-{suffix}");
    let link_message_id = format!("subflow-link-{suffix}");
    let intro_message_id = format!("subflow-intro-{suffix}");
    let state_message_id = format!("guided-state-{suffix}");
    let child_id = start.child_session.fields().session_id.clone();
    let result = |revision: i64| GuidedCreationSubflow {
        campaign_id: start.campaign_id.to_owned(),
        parent_session_id: start.parent_session_id.to_owned(),
        child_session_id: child_id.clone(),
        purpose: start.purpose.to_owned(),
        current_step: start.expected_step.to_owned(),
        status: "active".to_owned(),
        construction_revision: revision,
    };
    if let Some(replay) = parent_message(connection, start.parent_session_id, &state_message_id)? {
        let content = replay.content();
        let active = content.get("active_subflow").and_then(Json::as_object);
        let conflict = replay.kind() != SessionMessageKind::Evidence
            || content.get("kind") != Some(&Json::from("campaign_interview_state"))
            || !same(content.get("last_operation_id"), &Json::from(start.operation_id))
            || !active.is_some_and(|active| {
                same(active.get("child_session_id"), &Json::from(child_id.as_str()))
                    && same(active.get("purpose"), &Json::from(start.purpose))
            });
        if conflict {
            return Err(coded("IdempotencyConflict", "Creation Subflow identity payload does not match"));
        }
        // Python rolls back here; nothing was written, so committing is the same.
        return Ok((result(revision_of(content)?), false));
    }
    let parent = read_session(connection, start.parent_session_id)?;
    let messages = read_messages(connection, start.parent_session_id)?;
    let trigger = start.trigger_message_id.unwrap_or(&generated_trigger).to_owned();
    if let Some(given) = start.trigger_message_id {
        if !messages
            .iter()
            .any(|message| message.message_id() == given && message.kind() == SessionMessageKind::User)
        {
            return Err(coded("StaleRevision", "Creation Subflow trigger answer is unavailable"));
        }
    }
    let current = interview_state(&messages).map(|message| message.content().clone());
    let usable = current.as_ref().is_some_and(|state| {
        state.get("phase") == Some(&Json::from("draft"))
            && state.get("current_step") == Some(&Json::from(start.expected_step))
            && same(state.get("construction_revision"), &Json::from(start.expected_construction_revision))
            && state.get("active_subflow").is_none_or(Json::is_null)
    });
    if parent.campaign_id() != Some(start.campaign_id)
        || parent.role() != WriterRole::Builder
        || start.child_session.campaign_id() != Some(start.campaign_id)
        || !usable
    {
        return Err(coded("StaleRevision", "Campaign Interview cannot open this Creation Subflow"));
    }
    let current = current.expect("usable");
    let mut transcript: Vec<Json> = messages
        .iter()
        .filter(|message| matches!(message.kind(), SessionMessageKind::Talk | SessionMessageKind::User))
        .map(|message| Json::from(message.message_id()))
        .collect();
    if start.trigger_message_id.is_none() {
        transcript.push(Json::from(trigger.as_str()));
    }
    let next_revision = start.expected_construction_revision + 1;
    let active_subflow = object(vec![
        ("child_session_id", child_id.as_str().into()),
        ("purpose", start.purpose.into()),
        ("resume_step", start.expected_step.into()),
        ("trigger_message_id", trigger.as_str().into()),
        ("opened_revision", next_revision.into()),
    ]);
    let next_state = merged(
        current,
        vec![
            ("construction_revision", next_revision.into()),
            ("active_subflow", Json::Object(active_subflow)),
            ("last_operation_id", start.operation_id.into()),
        ],
    );
    if start.trigger_message_id.is_none() {
        let mut value = object(vec![("action", "create_new".into()), ("purpose", start.purpose.into())]);
        if start.purpose == "campaign_customization" {
            value.insert("requests".into(), start.visible_answer.into());
        }
        let content = object(vec![
            ("text", start.visible_answer.into()),
            ("interview_step", start.expected_step.into()),
            ("interview_value", Json::Object(value)),
        ]);
        append_message(
            connection,
            start.parent_session_id,
            &trigger,
            SessionMessageKind::User,
            &owned_payload(&Json::Object(content))?,
            None,
        )?;
    }
    insert_session(connection, start.child_session)?;
    let link = object(vec![
        ("kind", "creation_subflow_link".into()),
        ("campaign_id", start.campaign_id.into()),
        ("parent_session_id", start.parent_session_id.into()),
        ("purpose", start.purpose.into()),
        ("resume_step", start.expected_step.into()),
        ("trigger_message_id", trigger.as_str().into()),
        ("transcript_message_ids", Json::Array(transcript)),
    ]);
    append_message(
        connection,
        &child_id,
        &link_message_id,
        SessionMessageKind::Evidence,
        &owned_payload(&Json::Object(link))?,
        None,
    )?;
    let intro = if start.purpose == "adaptive_interpretation" {
        "I will interpret the exact artifact answer, show the material meaning clearly, and wait for you to confirm or edit it."
            .to_owned()
    } else {
        format!(
            "Tell me what you want from this {}. I will build and validate it before you decide whether to use it.",
            start.purpose.replace('_', " ")
        )
    };
    append_message(
        connection,
        &child_id,
        &intro_message_id,
        SessionMessageKind::Talk,
        &owned_payload(&Json::Object(object(vec![("text", intro.into())])))?,
        None,
    )?;
    append_message(
        connection,
        start.parent_session_id,
        &state_message_id,
        SessionMessageKind::Evidence,
        &owned_payload(&Json::Object(next_state))?,
        None,
    )?;
    Ok((result(next_revision), true))
}

/// `isinstance(value, Sequence) and bool(value)`: a non-empty list or string.
fn nonempty_sequence(value: Option<&Json>) -> bool {
    match value {
        Some(Json::Array(items)) => !items.is_empty(),
        Some(Json::String(text)) => !text.is_empty(),
        _ => false,
    }
}

/// The result, and whether anything was written (see [`start`]).
fn returned(
    connection: &Connection,
    request: &SubflowReturn<'_>,
) -> StoreResult<(GuidedCreationSubflow, bool)> {
    let suffix = suffix(request.operation_id);
    let return_message_id = format!("subflow-return-{suffix}");
    let question_message_id = format!("subflow-question-{suffix}");
    let state_message_id = format!("guided-state-{suffix}");
    let child_receipt_id = format!("subflow-receipt-{suffix}");
    let status = if request.use_result { "used" } else { "returned" };
    if let Some(replay) = parent_message(connection, request.parent_session_id, &state_message_id)? {
        let content = replay.content();
        let last = content.get("last_subflow").and_then(Json::as_object);
        let conflict = replay.kind() != SessionMessageKind::Evidence
            || !same(content.get("last_operation_id"), &Json::from(request.operation_id))
            || !last.is_some_and(|last| {
                same(last.get("child_session_id"), &Json::from(request.child_session_id))
                    // `returned.get("used") is not use_result`: the very bool.
                    && last.get("used") == Some(&Json::Bool(request.use_result))
            });
        if conflict {
            return Err(coded(
                "IdempotencyConflict",
                "Creation Subflow return identity payload does not match",
            ));
        }
        let last = last.expect("checked");
        return Ok((
            GuidedCreationSubflow {
                campaign_id: request.campaign_id.to_owned(),
                parent_session_id: request.parent_session_id.to_owned(),
                child_session_id: request.child_session_id.to_owned(),
                purpose: last.get("purpose").map(py_str).unwrap_or_else(|| "None".into()),
                current_step: content.get("current_step").map(py_str).unwrap_or_else(|| "None".into()),
                status: status.to_owned(),
                construction_revision: revision_of(content)?,
            },
            false,
        ));
    }
    // `read_context(parent)`: the session first, then its messages.
    read_session(connection, request.parent_session_id)?;
    let parent_messages = read_messages(connection, request.parent_session_id)?;
    let child = read_session(connection, request.child_session_id)?;
    let child_messages = read_messages(connection, request.child_session_id)?;
    let current = interview_state(&parent_messages).map(|message| message.content().clone());
    let active =
        current.as_ref().and_then(|state| state.get("active_subflow")).and_then(Json::as_object).cloned();
    let usable = current.as_ref().is_some_and(|state| {
        state.get("phase") == Some(&Json::from("draft"))
            && same(state.get("construction_revision"), &Json::from(request.expected_construction_revision))
    }) && active
        .as_ref()
        .is_some_and(|active| same(active.get("child_session_id"), &Json::from(request.child_session_id)));
    if !usable || child.campaign_id() != Some(request.campaign_id) || child.role() != WriterRole::Builder {
        return Err(coded("StaleRevision", "Creation Subflow is no longer active"));
    }
    let (current, active) = (current.expect("usable"), active.expect("usable"));
    let text = |key: &str| active.get(key).map(py_str).unwrap_or_else(|| "None".into());
    let (purpose, resume_step) = (text("purpose"), text("resume_step"));
    let allowed: &[&str] = match purpose.as_str() {
        "ruleset" => &["publish_ruleset_candidate"],
        "setting" => &["write_file"],
        "plan" | "campaign_customization" | "adaptive_interpretation" => {
            &["publish_campaign_plan", "write_file"]
        }
        "player_character" | "companion" => &["publish_participant_artifact"],
        _ => &[],
    };
    let result_of =
        |message: &SessionMessage| message.content().get("result").and_then(Json::as_object).cloned();
    let semantic = child_messages.iter().rev().find(|message| {
        message.kind() == SessionMessageKind::Evidence
            && message.content().get("tool_name") == Some(&Json::from("complete_creation_subflow"))
            && result_of(message).is_some()
    });
    if request.use_result {
        if let Some(receipt) = semantic {
            let result = result_of(receipt).expect("a mapping");
            if result.get("status") == Some(&Json::from("blocked"))
                || nonempty_sequence(result.get("boundary_conflicts"))
            {
                return Err(rejected(
                    "Creation Subflow conflicts with a hard Boundary; edit the Boundary, request, or created content \
                     before returning",
                    "creation_subflow_boundary_conflict",
                ));
            }
        }
    }
    let result_message = child_messages.iter().rev().find(|message| {
        message.kind() == SessionMessageKind::Evidence
            && message
                .content()
                .get("tool_name")
                .and_then(Json::as_str)
                .is_some_and(|name| allowed.contains(&name))
            && result_of(message).is_some_and(|result| {
                result.get("success") != Some(&Json::Bool(false))
                    && result.get("status") != Some(&Json::from("rejected"))
            })
    });
    if request.use_result
        && !semantic.is_some_and(|receipt| {
            result_of(receipt).expect("a mapping").get("status") == Some(&Json::from("ready"))
        })
    {
        return Err(rejected(
            "Builder has not marked this Creation Subflow semantically complete",
            "creation_subflow_semantic_incomplete",
        ));
    }
    if request.use_result
        && result_message.is_none()
        && !matches!(purpose.as_str(), "campaign_customization" | "adaptive_interpretation")
    {
        return Err(rejected(
            "Creation Subflow has no validated result to use",
            "creation_subflow_result_unavailable",
        ));
    }
    let selected = result_message.or(semantic);
    let selected_id = selected.map(|message| Json::from(message.message_id())).unwrap_or(Json::Null);
    let Some(step_index) = request.guided_steps.iter().position(|step| *step == resume_step) else {
        return Err(sylvia_domain::DomainError::value(format!("'{resume_step}' is not in tuple")).into());
    };
    let mut next_step = resume_step.clone();
    if request.use_result
        && purpose != "adaptive_interpretation"
        && step_index != request.guided_steps.len() - 1
    {
        next_step = request
            .next_steps
            .iter()
            .find(|(from, _)| *from == purpose)
            .map(|(_, to)| (*to).to_owned())
            .unwrap_or_else(|| request.guided_steps[step_index + 1].to_owned());
    }
    let next_revision = request.expected_construction_revision + 1;
    let mut participant_selection: Option<JsonMap> = None;
    if request.use_result && matches!(purpose.as_str(), "player_character" | "companion") {
        let Some(selected) = selected else {
            return Err(rejected(
                "Creation Subflow participant result is unavailable",
                "creation_subflow_result_unavailable",
            ));
        };
        let artifact_id =
            selected.content().get("result").and_then(Json::as_object).and_then(|result| result.get("id"));
        let Some(Json::String(artifact_id)) =
            artifact_id.filter(|id| id.as_str().is_some_and(|id| id.starts_with("participant-")))
        else {
            return Err(rejected(
                "Creation Subflow participant result is invalid",
                "creation_subflow_result_unavailable",
            ));
        };
        let previous_message_id =
            current.get("answers").and_then(Json::as_object).and_then(|answers| answers.get("participants"));
        let previous_selection = previous_message_id
            .and_then(|wanted| {
                parent_messages.iter().find(|message| &Json::from(message.message_id()) == wanted)
            })
            .and_then(|message| message.content().get("interview_value"))
            .and_then(Json::as_object)
            .cloned()
            .unwrap_or_default();
        let archetype_id = if purpose == "player_character" {
            artifact_id.clone()
        } else {
            match previous_selection.get("archetype_id") {
                Some(Json::String(previous)) if !previous.is_empty() => previous.clone(),
                _ => "open-adventurer".to_owned(),
            }
        };
        let mut companion_ids: Vec<String> = match previous_selection.get("companion_ids") {
            Some(Json::Array(items)) => items
                .iter()
                .filter_map(Json::as_str)
                .filter(|item| !item.is_empty())
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        };
        if purpose == "companion" && !companion_ids.contains(artifact_id) {
            companion_ids.push(artifact_id.clone());
        }
        participant_selection = Some(object(vec![
            ("action", "use_subflow_result".into()),
            ("purpose", purpose.as_str().into()),
            ("child_session_id", request.child_session_id.into()),
            ("result_message_id", selected.message_id().into()),
            ("archetype_id", archetype_id.into()),
            ("companion_ids", companion_ids.into_iter().map(Json::from).collect()),
        ]));
    }
    let interview_value = match participant_selection {
        Some(selection) => selection,
        None => object(vec![
            ("action", if request.use_result { "use_subflow_result" } else { "return_without_using" }.into()),
            ("purpose", purpose.as_str().into()),
            ("child_session_id", request.child_session_id.into()),
            ("result_message_id", selected_id.clone()),
        ]),
    };
    let return_content = object(vec![
        ("text", if request.use_result { "Use in Campaign & Return" } else { "Return Without Using" }.into()),
        ("interview_step", resume_step.as_str().into()),
        ("interview_value", Json::Object(interview_value)),
    ]);
    let Some(Json::Object(answers_value)) = current.get("answers") else {
        return Err(coded("SchemaIdentityError", "Campaign Interview answers are invalid"));
    };
    let mut answers: JsonMap =
        answers_value.iter().map(|(key, value)| (key.clone(), Json::from(py_str(value)))).collect();
    if request.use_result && resume_step != "review" && purpose != "adaptive_interpretation" {
        let answer = if purpose == "campaign_customization" {
            text("trigger_message_id")
        } else {
            return_message_id.clone()
        };
        answers.insert(resume_step.clone(), answer.into());
    }
    let mut retained: Vec<Json> = match current.get("subflows") {
        Some(Json::Array(items)) => items.clone(),
        Some(Json::String(text)) => text.chars().map(|c| Json::from(c.to_string())).collect(),
        _ => Vec::new(),
    };
    let returned = object(vec![
        ("child_session_id", request.child_session_id.into()),
        ("purpose", purpose.as_str().into()),
        ("resume_step", resume_step.as_str().into()),
        ("used", request.use_result.into()),
        ("status", status.into()),
        ("result_message_id", selected_id.clone()),
        ("returned_revision", next_revision.into()),
    ]);
    retained.push(Json::Object(returned.clone()));
    let next_state = merged(
        current,
        vec![
            ("current_step", next_step.as_str().into()),
            ("construction_revision", next_revision.into()),
            ("answers", Json::Object(answers)),
            ("active_subflow", Json::Null),
            ("subflows", Json::Array(retained)),
            ("last_subflow", Json::Object(returned)),
            ("last_operation_id", request.operation_id.into()),
            ("current_question_message_id", question_message_id.as_str().into()),
        ],
    );
    let question = request
        .guided_questions
        .iter()
        .find(|(step, _)| *step == next_step)
        .map(|(_, question)| *question)
        .ok_or_else(|| sylvia_domain::DomainError::uncaught("KeyError", format!("'{next_step}'")))?;
    append_message(
        connection,
        request.parent_session_id,
        &return_message_id,
        SessionMessageKind::User,
        &owned_payload(&Json::Object(return_content))?,
        None,
    )?;
    append_message(
        connection,
        request.parent_session_id,
        &question_message_id,
        SessionMessageKind::Talk,
        &owned_payload(&Json::Object(object(vec![
            ("text", question.into()),
            ("interview_step", next_step.as_str().into()),
        ])))?,
        None,
    )?;
    let receipt = object(vec![
        ("kind", "creation_subflow_return".into()),
        ("parent_session_id", request.parent_session_id.into()),
        ("status", status.into()),
        ("result_message_id", selected_id),
    ]);
    append_message(
        connection,
        request.child_session_id,
        &child_receipt_id,
        SessionMessageKind::Evidence,
        &owned_payload(&Json::Object(receipt))?,
        None,
    )?;
    append_message(
        connection,
        request.parent_session_id,
        &state_message_id,
        SessionMessageKind::Evidence,
        &owned_payload(&Json::Object(next_state))?,
        None,
    )?;
    update_session_status(connection, request.child_session_id, SessionStatus::Completed)?;
    Ok((
        GuidedCreationSubflow {
            campaign_id: request.campaign_id.to_owned(),
            parent_session_id: request.parent_session_id.to_owned(),
            child_session_id: request.child_session_id.to_owned(),
            purpose,
            current_step: next_step,
            status: status.to_owned(),
            construction_revision: next_revision,
        },
        true,
    ))
}

impl AuthorityStore {
    /// `SQLiteAuthorityStore.start_guided_creation_subflow`: a linked Builder session while the
    /// parent question stays suspended, in one immediate transaction.
    pub fn start_guided_creation_subflow(
        &self,
        request: &SubflowStart<'_>,
    ) -> StoreResult<GuidedCreationSubflow> {
        self.in_immediate(|connection| {
            crate::verify::verify_exact_schema_identity(
                connection,
                Some(crate::schema::CAMPAIGN_SCHEMA_VERSION),
            )?;
            let (result, wrote) = start(connection, request)?;
            if wrote {
                crate::stored::verify_stored_authority(connection)?;
            }
            Ok(result)
        })
    }

    /// `SQLiteAuthorityStore.return_guided_creation_subflow`: back to the suspended question,
    /// referencing (never copying) the child's work, in one immediate transaction.
    pub fn return_guided_creation_subflow(
        &self,
        request: &SubflowReturn<'_>,
    ) -> StoreResult<GuidedCreationSubflow> {
        self.in_immediate(|connection| {
            crate::verify::verify_exact_schema_identity(
                connection,
                Some(crate::schema::CAMPAIGN_SCHEMA_VERSION),
            )?;
            let (result, wrote) = returned(connection, request)?;
            if wrote {
                crate::stored::verify_stored_authority(connection)?;
            }
            Ok(result)
        })
    }
}
