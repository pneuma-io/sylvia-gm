//! The tool calls of a request's history, put right before it is sent.
//!
//! A saved conversation can be damaged: a call saved without its result, or a result without its
//! call. Model services refuse such a request, and the player's turn with it. [`complete`] sends
//! what is missing as missing, so the turn goes on; every connection's requests pass through it
//! ([`crate::context_fit`]).
//!
//! A saved conversation can also hold one id for two calls: some model servers number each
//! reply's calls from the start again, and a campaign can move between connections. A connection
//! that knows a call only by its id takes the second for the first: Claude Code replaces it with
//! words of its own in the history the model reads. So for those connections [`make_distinct`]
//! sends a later call that reuses an id under a new one, and its result with it. The new id
//! depends only on what comes before it, so a request that adds to an earlier one repeats that
//! one exactly.

use crate::types::transport;
use serde_json::json;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use sylvia_base::{Json, JsonMap};

/// What the model is told in place of a result that was never saved.
const NO_RESULT: &str = r#"{"status":"result_missing","message":"Sylvia has no saved result for this call. Do not take it as done: read the current state, and make the call again if it is still needed."}"#;

/// What goes before a result whose call was never saved.
const NO_CALL: &str = "The result of an earlier game call that is no longer in this conversation:";

fn field<'a>(message: &'a Json, key: &str) -> Option<&'a str> {
    message.get(key).and_then(Json::as_str)
}

fn call_ids(message: &Json) -> impl Iterator<Item = &str> {
    message
        .get("tool_calls")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(|call| field(call, "id"))
        .filter(|id| !id.is_empty())
}

/// The history with every call answered and every result called for; the same history when
/// nothing is missing. An unanswered call is one with no result before its id is used again.
pub(crate) fn complete(messages: &[Json]) -> Cow<'_, [Json]> {
    // The calls still open, by id: the message each is in.
    let mut open: HashMap<&str, usize> = HashMap::new();
    let mut unanswered: Vec<(usize, &str)> = Vec::new();
    let mut uncalled: HashSet<usize> = HashSet::new();
    for (index, message) in messages.iter().enumerate() {
        for id in call_ids(message) {
            if let Some(earlier) = open.insert(id, index) {
                unanswered.push((earlier, id));
            }
        }
        if field(message, "role") == Some("tool") {
            if let Some(id) = field(message, "tool_call_id").filter(|id| !id.is_empty()) {
                if open.remove(id).is_none() {
                    uncalled.insert(index);
                }
            }
        }
    }
    unanswered.extend(open.into_iter().map(|(id, index)| (index, id)));
    if unanswered.is_empty() && uncalled.is_empty() {
        return Cow::Borrowed(messages);
    }
    let missing: HashSet<(usize, &str)> = unanswered.into_iter().collect();
    let mut whole = Vec::with_capacity(messages.len() + missing.len());
    // Results that were never saved, held until the results saved beside them have gone.
    let mut held: Vec<Json> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        if field(message, "role") != Some("tool") {
            whole.append(&mut held);
        }
        if uncalled.contains(&index) {
            whole.append(&mut held);
            let result = message.get("content").and_then(Json::as_str).unwrap_or_default();
            let mut note = JsonMap::new();
            note.insert("role".into(), json!("system"));
            note.insert("content".into(), json!(format!("{NO_CALL} {result}")));
            whole.push(Json::Object(note));
            continue;
        }
        whole.push(message.clone());
        held.extend(
            call_ids(message)
                .filter(|id| missing.contains(&(index, *id)))
                .map(|id| json!({"role": "tool", "tool_call_id": id, "content": NO_RESULT})),
        );
    }
    whole.append(&mut held);
    Cow::Owned(whole)
}

/// Whether the connection is sent new ids for this history ([`make_distinct`]).
pub(crate) fn gets_new_ids(messages: &[Json], connection: &str) -> bool {
    let by_id = [
        transport::ANTHROPIC_MESSAGES,
        transport::RESPONSES,
        transport::CODEX_APP_SERVER,
        transport::CLAUDE_CODE,
    ];
    let mut seen = HashSet::new();
    by_id.contains(&connection) && !messages.iter().flat_map(call_ids).all(|id| seen.insert(id))
}

/// An id in a request, in the request's order.
pub(crate) enum Id<'a> {
    Call(&'a mut Json),
    Result(&'a mut Json),
}

/// Give each call that reuses an id a new one, and its result the same.
pub(crate) fn make_distinct<'a>(ids: impl Iterator<Item = Id<'a>>) {
    let mut taken: HashSet<String> = HashSet::new();
    let mut sent_as: HashMap<String, String> = HashMap::new();
    for id in ids {
        match id {
            Id::Call(id) => {
                let Some(own) = id.as_str().filter(|own| !own.is_empty()).map(str::to_owned) else {
                    continue;
                };
                let new = std::iter::once(own.clone())
                    .chain((2u64..).map(|count| format!("{own}-{count}")))
                    .find(|id| !taken.contains(id))
                    .expect("an endless supply of ids");
                taken.insert(new.clone());
                if new != own {
                    *id = Json::String(new.clone());
                }
                sent_as.insert(own, new);
            }
            Id::Result(id) => {
                if let Some(new) = id.as_str().and_then(|own| sent_as.get(own)) {
                    *id = Json::String(new.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `c:` a call, `r:` a result; the ids they are sent under.
    fn sent(ids: &[&str]) -> Vec<String> {
        let mut values: Vec<(bool, Json)> =
            ids.iter().map(|id| (id.starts_with("c:"), json!(id[2..]))).collect();
        make_distinct(values.iter_mut().map(|(call, id)| if *call { Id::Call(id) } else { Id::Result(id) }));
        values.iter().map(|(_, id)| id.as_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn ids_used_once_are_kept() {
        assert_eq!(sent(&["c:a", "c:b", "r:a", "r:b"]), ["a", "b", "a", "b"]);
    }

    #[test]
    fn a_reused_id_is_sent_as_a_new_one_with_its_result() {
        assert_eq!(sent(&["c:a", "r:a", "c:a", "r:a", "c:a", "r:a"]), ["a", "a", "a-2", "a-2", "a-3", "a-3"]);
    }

    #[test]
    fn a_new_id_is_never_one_already_taken() {
        assert_eq!(
            sent(&["c:a", "c:a-2", "r:a", "r:a-2", "c:a", "r:a"]),
            ["a", "a-2", "a", "a-2", "a-3", "a-3"]
        );
    }

    fn call(ids: &[&str]) -> Json {
        let calls: Vec<Json> = ids
            .iter()
            .map(|id| json!({"id": id, "type": "function", "function": {"name": "roll", "arguments": "{}"}}))
            .collect();
        json!({"role": "assistant", "content": null, "tool_calls": calls})
    }

    fn result(id: &str) -> Json {
        json!({"role": "tool", "tool_call_id": id, "content": format!("rolled {id}")})
    }

    fn missing(id: &str) -> Json {
        json!({"role": "tool", "tool_call_id": id, "content": NO_RESULT})
    }

    fn says(text: &str) -> Json {
        json!({"role": "user", "content": text})
    }

    #[test]
    fn a_whole_history_is_sent_as_it_is() {
        let history = [
            says("Go."),
            call(&["a", "b"]),
            result("b"),
            result("a"),
            says("On."),
            call(&["a"]),
            result("a"),
        ];
        assert!(matches!(complete(&history), Cow::Borrowed(_)));
    }

    #[test]
    fn a_call_without_its_result_is_answered_after_the_results_beside_it() {
        let history = [says("Go."), call(&["a", "b"]), result("b"), says("On.")];
        let whole = [says("Go."), call(&["a", "b"]), result("b"), missing("a"), says("On.")];
        assert_eq!(complete(&history).as_ref(), whole);
        assert_eq!(complete(&[call(&["a"])]).as_ref(), [call(&["a"]), missing("a")]);
        // The id's next call has a result, and this one still has none.
        let history = [call(&["a"]), says("On."), call(&["a"]), result("a")];
        let whole = [call(&["a"]), missing("a"), says("On."), call(&["a"]), result("a")];
        assert_eq!(complete(&history).as_ref(), whole);
    }

    #[test]
    fn a_result_without_its_call_is_still_told() {
        let whole = complete(&[says("Go."), result("a"), says("On.")]).into_owned();
        assert_eq!(whole[1], json!({"role": "system", "content": format!("{NO_CALL} rolled a")}));
        assert_eq!((&whole[0], &whole[2]), (&says("Go."), &says("On.")));
    }

    #[test]
    fn what_is_put_right_needs_nothing_more() {
        let damaged = [result("x"), call(&["a", "b"]), says("Go."), call(&["a"]), result("a"), result("a")];
        let whole = complete(&damaged).into_owned();
        assert!(matches!(complete(&whole), Cow::Borrowed(_)));
    }

    /// How often each connection's own request carries the call `rolled`: once for each time it was
    /// made, in a history where two calls share an id.
    #[test]
    fn every_connections_request_carries_each_call_once() {
        let made = |dice: &str| {
            let arguments = json!({"dice": dice}).to_string();
            json!({"role": "assistant", "content": null, "tool_calls": [
                {"id": "a", "type": "function", "function": {"name": "roll", "arguments": arguments}}]})
        };
        let history =
            [says("Go."), made("d4"), result("a"), says("On."), made("d6"), result("a"), says("And?")];
        let none = JsonMap::new();
        let chat = crate::chat::format_request("m", &history, None, true, &none);
        let responses = crate::responses::format_request("m", &history, None, true, &none).unwrap();
        let anthropic = crate::anthropic::format_request("m", &history, None, true, &none).unwrap();
        let gemini = crate::gemini::request_representation(&history, None, &none).unwrap();
        let codex = crate::chatgpt::thread::app_server_request("m", &history, None).unwrap();
        let ollama = crate::ollama_native::native_body(&Json::Object(chat.clone()), None);
        let mut ids = crate::claude::transcript::RecordIds {
            uuid4: &mut || [7; 16],
            now: &|| "2026-12-25T00:00:00+00:00".to_owned(),
        };
        let workspace = std::path::Path::new("workspace");
        let claude =
            crate::claude::transcript::prepare_request(&history, None, "m", workspace, None, &mut ids)
                .unwrap();
        for (connection, request) in [
            ("chat completions", Json::Object(chat).to_string()),
            ("responses", Json::Object(responses).to_string()),
            ("anthropic messages", Json::Object(anthropic).to_string()),
            ("gemini", Json::Object(gemini).to_string()),
            ("chatgpt sign-in", Json::Array(codex.items).to_string()),
            ("ollama", ollama.to_string()),
            ("claude sign-in", Json::Array(claude.records).to_string()),
        ] {
            for dice in ["d4", "d6"] {
                assert_eq!(request.matches(dice).count(), 1, "{connection}: {request}");
            }
        }
    }

    #[test]
    fn only_connections_that_know_a_call_by_its_id_get_new_ones() {
        let history = [call(&["a"]), result("a"), call(&["a"]), result("a")];
        assert!(gets_new_ids(&history, transport::CLAUDE_CODE));
        assert!(!gets_new_ids(&history, transport::CHAT_COMPLETIONS));
        assert!(!gets_new_ids(&history[..2], transport::CLAUDE_CODE));
    }
}
