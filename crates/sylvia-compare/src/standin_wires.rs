//! The stand-in's other wire formats: OpenAI Responses, Anthropic Messages and Gemini
//! `generateContent`, beside Chat Completions (#117).
//!
//! Each request is read into the Chat Completions shape the stand-in's script reads
//! (`messages` with `tool_calls` and `tool` results, `tools` as functions), so the same markers
//! and replies work on every wire; the reply is then written in the request's own wire format,
//! as a stream or a whole body. Only the fields Sylvia's transports read are written.

use serde_json::{json, Map, Value as Json};

/// A request's wire format, from its path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wire {
    Chat,
    Responses,
    Messages,
    /// `streamGenerateContent` when `stream`, else `generateContent`.
    Gemini {
        stream: bool,
    },
}

/// The wire a `POST` to `path` speaks, if any.
pub(super) fn wire_of(path: &str) -> Option<Wire> {
    let path = path.split('?').next().unwrap_or(path).trim_end_matches('/');
    if path.ends_with("/chat/completions") {
        Some(Wire::Chat)
    } else if path.ends_with("/responses") {
        Some(Wire::Responses)
    } else if path.ends_with("/messages") {
        Some(Wire::Messages)
    } else if path.ends_with(":streamGenerateContent") {
        Some(Wire::Gemini { stream: true })
    } else if path.ends_with(":generateContent") {
        Some(Wire::Gemini { stream: false })
    } else {
        None
    }
}

/// What the stand-in answers, in any wire.
pub(super) enum Out<'a> {
    Call { tool: &'a str, arguments: &'a str, id: &'a str },
    Text(&'a str),
}

/// One server-sent event: an optional `event:` name and its data.
pub(super) type Event = (Option<&'static str>, Json);

fn text_of(content: Option<&Json>) -> String {
    match content {
        Some(Json::String(text)) => text.clone(),
        Some(Json::Array(parts)) => parts
            .iter()
            .filter_map(|part| part.get("text").and_then(Json::as_str).or_else(|| part.as_str()))
            .collect(),
        Some(Json::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn function(name: &str) -> Json {
    json!({"type": "function", "function": {"name": name}})
}

fn call(id: &str, name: &str, arguments: String) -> Json {
    json!({"role": "assistant", "content": null,
           "tool_calls": [{"id": id, "type": "function", "function": {"name": name, "arguments": arguments}}]})
}

fn str_of<'a>(value: &'a Json, key: &str) -> &'a str {
    value.get(key).and_then(Json::as_str).unwrap_or("")
}

/// The request in the Chat Completions shape the stand-in's script reads.
pub(super) fn chat_view(wire: Wire, body: &Json) -> Json {
    match wire {
        Wire::Chat => body.clone(),
        Wire::Responses => responses_view(body),
        Wire::Messages => messages_view(body),
        Wire::Gemini { stream } => gemini_view(body, stream),
    }
}

fn responses_view(body: &Json) -> Json {
    let mut messages = Vec::new();
    if let Some(instructions) = body.get("instructions").and_then(Json::as_str) {
        messages.push(json!({"role": "system", "content": instructions}));
    }
    for item in body.get("input").and_then(Json::as_array).into_iter().flatten() {
        match item.get("type").and_then(Json::as_str) {
            Some("function_call") => messages.push(call(
                str_of(item, "call_id"),
                str_of(item, "name"),
                str_of(item, "arguments").to_owned(),
            )),
            Some("function_call_output") => messages.push(json!({
                "role": "tool", "tool_call_id": str_of(item, "call_id"), "content": text_of(item.get("output")),
            })),
            _ => {
                if let Some(role) = item.get("role").and_then(Json::as_str) {
                    messages.push(json!({"role": role, "content": text_of(item.get("content"))}));
                }
            }
        }
    }
    let tools: Vec<Json> = body
        .get("tools")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(|tool| tool.get("name").and_then(Json::as_str).map(function))
        .collect();
    json!({"messages": messages, "tools": tools, "stream": body.get("stream").cloned().unwrap_or(Json::Bool(false))})
}

fn messages_view(body: &Json) -> Json {
    let mut messages = Vec::new();
    if body.get("system").is_some() {
        messages.push(json!({"role": "system", "content": text_of(body.get("system"))}));
    }
    for message in body.get("messages").and_then(Json::as_array).into_iter().flatten() {
        let role = str_of(message, "role");
        let blocks = match message.get("content") {
            Some(Json::Array(blocks)) => blocks.clone(),
            other => vec![json!({"type": "text", "text": text_of(other)})],
        };
        if role == "assistant" {
            let text: String = blocks
                .iter()
                .filter(|block| block.get("type").and_then(Json::as_str) == Some("text"))
                .map(|block| str_of(block, "text"))
                .collect();
            let calls: Vec<Json> = blocks
                .iter()
                .filter(|block| block.get("type").and_then(Json::as_str) == Some("tool_use"))
                .map(|block| {
                    json!({"id": str_of(block, "id"), "type": "function", "function": {
                        "name": str_of(block, "name"),
                        "arguments": block.get("input").map_or_else(|| "{}".to_owned(), Json::to_string),
                    }})
                })
                .collect();
            let mut out = Map::new();
            out.insert("role".into(), "assistant".into());
            out.insert("content".into(), if text.is_empty() { Json::Null } else { text.into() });
            if !calls.is_empty() {
                out.insert("tool_calls".into(), Json::Array(calls));
            }
            messages.push(Json::Object(out));
            continue;
        }
        // A user turn: its tool results first, then each text block as its own message, as
        // Sylvia's Chat Completions request holds them.
        for block in &blocks {
            if block.get("type").and_then(Json::as_str) == Some("tool_result") {
                messages.push(json!({"role": "tool",
                    "tool_call_id": str_of(block, "tool_use_id"), "content": text_of(block.get("content"))}));
            }
        }
        for block in &blocks {
            if block.get("type").and_then(Json::as_str) == Some("text") {
                messages.push(json!({"role": role, "content": str_of(block, "text")}));
            }
        }
    }
    let tools: Vec<Json> = body
        .get("tools")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(|tool| tool.get("name").and_then(Json::as_str).map(function))
        .collect();
    json!({"messages": messages, "tools": tools, "stream": body.get("stream").cloned().unwrap_or(Json::Bool(false))})
}

fn gemini_view(body: &Json, stream: bool) -> Json {
    let mut messages = Vec::new();
    if let Some(system) = body.get("systemInstruction") {
        messages.push(json!({"role": "system", "content": text_of(system.get("parts"))}));
    }
    for content in body.get("contents").and_then(Json::as_array).into_iter().flatten() {
        let parts = content.get("parts").and_then(Json::as_array).cloned().unwrap_or_default();
        if str_of(content, "role") == "model" {
            let text: String =
                parts.iter().filter_map(|part| part.get("text").and_then(Json::as_str)).collect();
            let calls: Vec<Json> = parts
                .iter()
                .filter_map(|part| part.get("functionCall"))
                .map(|function| {
                    let name = str_of(function, "name");
                    let id = function.get("id").and_then(Json::as_str).unwrap_or(name);
                    json!({"id": id, "type": "function", "function": {
                        "name": name,
                        "arguments": function.get("args").map_or_else(|| "{}".to_owned(), Json::to_string),
                    }})
                })
                .collect();
            let mut out = Map::new();
            out.insert("role".into(), "assistant".into());
            out.insert("content".into(), if text.is_empty() { Json::Null } else { text.into() });
            if !calls.is_empty() {
                out.insert("tool_calls".into(), Json::Array(calls));
            }
            messages.push(Json::Object(out));
            continue;
        }
        for part in &parts {
            if let Some(response) = part.get("functionResponse") {
                let id =
                    response.get("id").and_then(Json::as_str).unwrap_or_else(|| str_of(response, "name"));
                messages.push(json!({"role": "tool", "tool_call_id": id,
                    "content": response.get("response").map_or_else(String::new, Json::to_string)}));
            }
        }
        for part in &parts {
            if let Some(text) = part.get("text").and_then(Json::as_str) {
                messages.push(json!({"role": "user", "content": text}));
            }
        }
    }
    let tools: Vec<Json> = body
        .get("tools")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(|tool| tool.get("functionDeclarations").and_then(Json::as_array))
        .flatten()
        .filter_map(|declaration| declaration.get("name").and_then(Json::as_str).map(function))
        .collect();
    json!({"messages": messages, "tools": tools, "stream": stream})
}

/// Usage every reply reports: 10 in, 30 out, as the Chat Completions answers do.
fn usage(wire: Wire) -> Json {
    match wire {
        Wire::Chat => json!({"prompt_tokens": 10, "completion_tokens": 30, "total_tokens": 40}),
        Wire::Responses => json!({"input_tokens": 10, "output_tokens": 30, "total_tokens": 40,
            "input_tokens_details": {"cached_tokens": 0}, "output_tokens_details": {"reasoning_tokens": 0}}),
        Wire::Messages => json!({"input_tokens": 10, "output_tokens": 30}),
        Wire::Gemini { .. } => {
            json!({"promptTokenCount": 10, "candidatesTokenCount": 30, "totalTokenCount": 40})
        }
    }
}

/// Arguments as a JSON object, for the wires that carry them parsed (Messages, Gemini). Text
/// that is not an object goes as `{"_raw": text}`: those wires cannot carry it at all.
fn arguments_object(arguments: &str) -> Json {
    match serde_json::from_str::<Json>(arguments) {
        Ok(Json::Object(map)) => Json::Object(map),
        _ => json!({"_raw": arguments}),
    }
}

fn responses_output(out: &Out<'_>) -> Json {
    match out {
        Out::Call { tool, arguments, id } => json!([{"type": "function_call", "id": format!("fc_{id}"),
            "call_id": id, "name": tool, "arguments": arguments, "status": "completed"}]),
        Out::Text(text) => json!([{"type": "message", "id": "msg_standin", "role": "assistant",
            "status": "completed", "content": [{"type": "output_text", "text": text, "annotations": []}]}]),
    }
}

fn responses_object(out: &Out<'_>, model: &str) -> Json {
    json!({"id": "resp_standin", "object": "response", "status": "completed", "model": model,
           "output": responses_output(out), "usage": usage(Wire::Responses)})
}

fn messages_content(out: &Out<'_>) -> (Json, &'static str) {
    match out {
        Out::Call { tool, arguments, id } => (
            json!([{"type": "tool_use", "id": id, "name": tool, "input": arguments_object(arguments)}]),
            "tool_use",
        ),
        Out::Text(text) => (json!([{"type": "text", "text": text}]), "end_turn"),
    }
}

fn gemini_object(parts: Json, finish: Option<&str>) -> Json {
    let mut candidate = Map::new();
    candidate.insert("content".into(), json!({"role": "model", "parts": parts}));
    if let Some(finish) = finish {
        candidate.insert("finishReason".into(), finish.into());
    }
    candidate.insert("index".into(), 0.into());
    json!({"candidates": [Json::Object(candidate)], "usageMetadata": usage(Wire::Gemini { stream: true })})
}

fn gemini_parts(out: &Out<'_>) -> Json {
    match out {
        Out::Call { tool, arguments, id } => {
            json!([{"functionCall": {"id": id, "name": tool, "args": arguments_object(arguments)}}])
        }
        Out::Text(text) => json!([{"text": text}]),
    }
}

/// The whole (non-streaming) reply body.
pub(super) fn reply_body(wire: Wire, out: &Out<'_>, model: &str) -> Json {
    match wire {
        Wire::Chat => unreachable!("Chat Completions keeps its own writer"),
        Wire::Responses => responses_object(out, model),
        Wire::Messages => {
            let (content, stop) = messages_content(out);
            json!({"id": "msg_standin", "type": "message", "role": "assistant", "model": model,
                   "content": content, "stop_reason": stop, "stop_sequence": null, "usage": usage(wire)})
        }
        Wire::Gemini { .. } => gemini_object(gemini_parts(out), Some("STOP")),
    }
}

fn words(text: &str) -> Vec<String> {
    let words: Vec<&str> = text.split(' ').collect();
    words
        .iter()
        .enumerate()
        .map(
            |(position, word)| {
                if position + 1 == words.len() {
                    (*word).to_owned()
                } else {
                    format!("{word} ")
                }
            },
        )
        .collect()
}

fn pieces(text: &str) -> Vec<String> {
    let characters: Vec<char> = text.chars().collect();
    characters.chunks(64).map(|piece| piece.iter().collect()).collect()
}

/// The events of a streamed reply.
pub(super) fn reply_events(wire: Wire, out: &Out<'_>, model: &str) -> Vec<Event> {
    let mut events: Vec<Event> = Vec::new();
    match wire {
        Wire::Chat => unreachable!("Chat Completions keeps its own writer"),
        Wire::Responses => {
            events.push((Some("response.created"), json!({"type": "response.created",
                "response": {"id": "resp_standin", "object": "response", "status": "in_progress", "model": model, "output": []}})));
            match out {
                Out::Call { tool, arguments, id } => {
                    events.push((
                        Some("response.output_item.added"),
                        json!({"type": "response.output_item.added",
                        "output_index": 0, "item": {"type": "function_call", "id": format!("fc_{id}"),
                        "call_id": id, "name": tool, "arguments": ""}}),
                    ));
                    for piece in pieces(arguments) {
                        events.push((
                            Some("response.function_call_arguments.delta"),
                            json!({
                            "type": "response.function_call_arguments.delta", "output_index": 0,
                            "item_id": format!("fc_{id}"), "delta": piece}),
                        ));
                    }
                }
                Out::Text(text) => {
                    for word in words(text) {
                        events.push((
                            Some("response.output_text.delta"),
                            json!({
                            "type": "response.output_text.delta", "output_index": 0, "content_index": 0,
                            "item_id": "msg_standin", "delta": word}),
                        ));
                    }
                }
            }
            events.push((
                Some("response.completed"),
                json!({"type": "response.completed", "response": responses_object(out, model)}),
            ));
        }
        Wire::Messages => {
            events.push((Some("message_start"), json!({"type": "message_start", "message": {
                "id": "msg_standin", "type": "message", "role": "assistant", "model": model, "content": [],
                "stop_reason": null, "stop_sequence": null, "usage": {"input_tokens": 10, "output_tokens": 1}}})));
            let stop = match out {
                Out::Call { tool, arguments, id } => {
                    events.push((
                        Some("content_block_start"),
                        json!({"type": "content_block_start", "index": 0,
                        "content_block": {"type": "tool_use", "id": id, "name": tool, "input": {}}}),
                    ));
                    let parsed = arguments_object(arguments).to_string();
                    for piece in pieces(&parsed) {
                        events.push((
                            Some("content_block_delta"),
                            json!({"type": "content_block_delta", "index": 0,
                            "delta": {"type": "input_json_delta", "partial_json": piece}}),
                        ));
                    }
                    "tool_use"
                }
                Out::Text(text) => {
                    events.push((
                        Some("content_block_start"),
                        json!({"type": "content_block_start", "index": 0,
                        "content_block": {"type": "text", "text": ""}}),
                    ));
                    for word in words(text) {
                        events.push((
                            Some("content_block_delta"),
                            json!({"type": "content_block_delta", "index": 0,
                            "delta": {"type": "text_delta", "text": word}}),
                        ));
                    }
                    "end_turn"
                }
            };
            events.push((Some("content_block_stop"), json!({"type": "content_block_stop", "index": 0})));
            events.push((
                Some("message_delta"),
                json!({"type": "message_delta",
                "delta": {"stop_reason": stop, "stop_sequence": null}, "usage": {"output_tokens": 30}}),
            ));
            events.push((Some("message_stop"), json!({"type": "message_stop"})));
        }
        Wire::Gemini { .. } => match out {
            Out::Call { .. } => events.push((None, gemini_object(gemini_parts(out), Some("STOP")))),
            Out::Text(text) => {
                let words = words(text);
                let last = words.len() - 1;
                for (position, word) in words.into_iter().enumerate() {
                    let finish = (position == last).then_some("STOP");
                    events.push((None, gemini_object(json!([{"text": word}]), finish)));
                }
            }
        },
    }
    events
}

/// The first events of a reply that is then held or cut off: `text` and no ending.
pub(super) fn partial_events(wire: Wire, text: &str, model: &str) -> Vec<Event> {
    match wire {
        Wire::Chat => unreachable!("Chat Completions keeps its own writer"),
        Wire::Responses => vec![(
            Some("response.output_text.delta"),
            json!({
            "type": "response.output_text.delta", "output_index": 0, "content_index": 0,
            "item_id": "msg_standin", "delta": text}),
        )],
        Wire::Messages => vec![
            (
                Some("message_start"),
                json!({"type": "message_start", "message": {"id": "msg_standin",
                "type": "message", "role": "assistant", "model": model, "content": [], "stop_reason": null,
                "stop_sequence": null, "usage": {"input_tokens": 10, "output_tokens": 1}}}),
            ),
            (
                Some("content_block_start"),
                json!({"type": "content_block_start", "index": 0,
                "content_block": {"type": "text", "text": ""}}),
            ),
            (
                Some("content_block_delta"),
                json!({"type": "content_block_delta", "index": 0,
                "delta": {"type": "text_delta", "text": text}}),
            ),
        ],
        Wire::Gemini { .. } => vec![(None, gemini_object(json!([{"text": text}]), None))],
    }
}

/// Server-sent events as text.
pub(super) fn event_text(events: &[Event]) -> String {
    let mut body = String::new();
    for (name, data) in events {
        if let Some(name) = name {
            body.push_str("event: ");
            body.push_str(name);
            body.push('\n');
        }
        body.push_str("data: ");
        body.push_str(&data.to_string());
        body.push_str("\n\n");
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wires_are_told_apart_by_path() {
        assert_eq!(wire_of("/v1/chat/completions"), Some(Wire::Chat));
        assert_eq!(wire_of("/v1/responses"), Some(Wire::Responses));
        assert_eq!(wire_of("/v1/messages"), Some(Wire::Messages));
        assert_eq!(
            wire_of("/v1/models/m:streamGenerateContent?alt=sse"),
            Some(Wire::Gemini { stream: true })
        );
        assert_eq!(wire_of("/v1/models/m:generateContent"), Some(Wire::Gemini { stream: false }));
        assert_eq!(wire_of("/v1/embeddings"), None);
    }

    /// Each wire's call, result and player text read as the same Chat Completions exchange.
    #[test]
    fn every_wire_reads_as_the_same_chat_exchange() {
        let expected = json!([
            {"role": "user", "content": "I look."},
            {"role": "assistant", "content": null, "tool_calls": [{"id": "c1", "type": "function",
                "function": {"name": "roll", "arguments": "{\"n\":2}"}}]},
            {"role": "tool", "tool_call_id": "c1", "content": "{\"total\":7}"},
            {"role": "user", "content": "Again."},
        ]);
        let responses = json!({"stream": true, "tools": [{"type": "function", "name": "roll"}], "input": [
            {"role": "user", "content": "I look."},
            {"type": "function_call", "call_id": "c1", "name": "roll", "arguments": "{\"n\":2}"},
            {"type": "function_call_output", "call_id": "c1", "output": "{\"total\":7}"},
            {"role": "user", "content": "Again."},
        ]});
        let messages = json!({"stream": true, "tools": [{"name": "roll"}], "messages": [
            {"role": "user", "content": "I look."},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "c1", "name": "roll", "input": {"n": 2}}]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "c1", "content": "{\"total\":7}"},
                                         {"type": "text", "text": "Again."}]},
        ]});
        let gemini = json!({"tools": [{"functionDeclarations": [{"name": "roll"}]}], "contents": [
            {"role": "user", "parts": [{"text": "I look."}]},
            {"role": "model", "parts": [{"functionCall": {"id": "c1", "name": "roll", "args": {"n": 2}}}]},
            {"role": "user", "parts": [{"functionResponse": {"id": "c1", "name": "roll", "response": {"total": 7}}},
                                       {"text": "Again."}]},
        ]});
        for (wire, body) in [
            (Wire::Responses, responses),
            (Wire::Messages, messages),
            (Wire::Gemini { stream: true }, gemini),
        ] {
            let view = chat_view(wire, &body);
            assert_eq!(view["messages"], expected, "{wire:?}");
            assert_eq!(
                view["tools"],
                json!([{"type": "function", "function": {"name": "roll"}}]),
                "{wire:?}"
            );
            assert_eq!(view["stream"], json!(true), "{wire:?}");
        }
    }
}
