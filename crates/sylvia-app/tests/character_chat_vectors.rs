//! `application/character_chat.py` against Python's answers (`tests/vectors/character_chat_vectors.json`,
//! written by `generate_character_chat_vectors.py`).
//!
//! Each script runs its steps on a fresh storage root, as Python did: cards saved, chats
//! created, opened, listed and sent to, files damaged. Every step's result (or what it raised:
//! class, code, message), the messages each send's scripted `generate` was given, and every file
//! left in `character-chats` must be Python's; the files byte for byte. The pure cases compare
//! `persona_prompt`, `clean_reply`, `substitute` and `validate_model_choice`.

mod intended;

use serde_json::{json, Value as Json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use sylvia_app::character_chat::{
    chat_catalog, chat_projection, clean_reply, create_chat_at, load_chat, persona_prompt, send_message_at,
    substitute, validate_model_choice, CharacterChat, ChatFailure, CreateChat, ReplyFuture, SendMessage,
};
use sylvia_app::character_profiles::save_character_profile;
use sylvia_base::pyjson::{self, Dump};
use sylvia_base::JsonMap;
use sylvia_domain::error::DomainError;

fn vectors() -> Json {
    serde_json::from_str(include_str!("vectors/character_chat_vectors.json"))
        .expect("vector file is valid JSON")
}

fn raised(error: &DomainError) -> Json {
    json!(["error", error.python_class(), error.code(), error.message()])
}

fn chat_record(chat: &CharacterChat) -> Json {
    json!({
        "chat_id": chat.chat_id, "artifact_id": chat.artifact_id, "content_sha256": chat.content_sha256,
        "character_name": chat.character_name, "character_summary": chat.character_summary,
        "user_name": chat.user_name, "provider_id": chat.provider_id, "model_id": chat.model_id,
        "created_at": chat.created_at, "updated_at": chat.updated_at,
        "messages": chat.messages.iter().map(|m| json!([m.sequence, m.role, m.text, m.operation])).collect::<Vec<_>>(),
    })
}

/// The storage root in a value, written `<ROOT>`, with Windows separators as `/`.
fn mask(value: &Json, base: &Path) -> Json {
    match value {
        Json::String(text) => {
            let real = base.to_string_lossy().into_owned();
            let text = text.replace(&real.replace('\\', "\\\\"), "<ROOT>").replace(&real, "<ROOT>");
            Json::String(text.replace("\\\\", "/").replace('\\', "/"))
        }
        Json::Array(items) => Json::Array(items.iter().map(|item| mask(item, base)).collect()),
        Json::Object(map) => {
            Json::Object(map.iter().map(|(key, item)| (key.clone(), mask(item, base))).collect())
        }
        other => other.clone(),
    }
}

fn files(storage: &Path) -> Json {
    let folder = storage.join("character-chats");
    if !folder.is_dir() {
        return json!([]);
    }
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    Json::Array(
        names
            .into_iter()
            .map(|name| {
                let path = folder.join(&name);
                let regular = std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file());
                let text = regular.then(|| String::from_utf8(std::fs::read(&path).unwrap()).unwrap());
                json!([name, text])
            })
            .collect(),
    )
}

#[derive(Default)]
struct Refs {
    cards: Vec<(String, String)>,
    chats: Vec<String>,
    originals: std::collections::HashMap<String, String>,
}

fn chat_of(step: &Json, refs: &Refs) -> String {
    match step.get("chat") {
        Some(index) => refs.chats[index.as_u64().unwrap() as usize].clone(),
        None => step["chat_id"].as_str().unwrap().to_owned(),
    }
}

fn remove(path: &Path) {
    if path.is_dir() {
        std::fs::remove_dir_all(path).unwrap();
    } else {
        std::fs::remove_file(path).unwrap();
    }
}

/// `write_chat`: the chat file as first saved, with fields set or deleted.
fn write_chat(storage: &Path, step: &Json, refs: &mut Refs) {
    let chat_id = chat_of(step, refs);
    let path = storage.join("character-chats").join(format!("{chat_id}.json"));
    let original =
        refs.originals.entry(chat_id).or_insert_with(|| std::fs::read_to_string(&path).unwrap()).clone();
    let mut value = pyjson::loads(&original).unwrap();
    for (key, item) in step.get("set").and_then(Json::as_object).into_iter().flatten() {
        let parts: Vec<&str> = key.split('/').collect();
        let mut target = &mut value;
        for part in &parts[..parts.len() - 1] {
            target = match target {
                Json::Array(items) => &mut items[part.parse::<usize>().unwrap()],
                Json::Object(map) => map.get_mut(*part).unwrap(),
                _ => panic!("a container"),
            };
        }
        let last = parts[parts.len() - 1];
        match target {
            Json::Object(map) if item == "<delete>" => {
                map.shift_remove(last);
            }
            Json::Array(items) => items[last.parse::<usize>().unwrap()] = item.clone(),
            Json::Object(map) => {
                map.insert(last.to_owned(), item.clone());
            }
            _ => panic!("a container"),
        }
    }
    if let Some(count) = step.get("messages_of").and_then(Json::as_u64) {
        value["messages"] = Json::Array(
            (0..count)
                .map(|index| json!({"sequence": index + 1, "role": if index % 2 == 1 { "user" } else { "character" }, "text": "x"}))
                .collect(),
        );
    }
    let dump = Dump {
        sort_keys: false,
        ensure_ascii: false,
        item_separator: ",",
        key_separator: ": ",
        indent: Some(1),
    };
    std::fs::write(&path, pyjson::dumps(&value, dump)).unwrap();
}

async fn run_step(base: &Path, step: &Json, refs: &mut Refs, cards: &Json, now: &mut String) -> Json {
    let storage = base.join("storage");
    if let Some(at) = step.get("now").and_then(Json::as_str) {
        *now = at.to_owned();
    }
    let mut record = JsonMap::new();
    let op = step["op"].as_str().unwrap();
    let outcome: Option<Json> = match op {
        "save_card" => {
            let source = cards[step["card"].as_str().unwrap()].as_str().unwrap();
            Some(
                match save_character_profile(
                    &storage,
                    step["operation_id"].as_str().unwrap(),
                    source.as_bytes(),
                ) {
                    Ok(profile) => {
                        refs.cards.push((profile.artifact_id.clone(), profile.content_sha256.clone()));
                        json!(["ok", profile.artifact_id])
                    }
                    Err(error) => raised(&error),
                },
            )
        }
        "create" => {
            let (artifact, digest) = match step.get("card") {
                Some(index) => refs.cards[index.as_u64().unwrap() as usize].clone(),
                None => (
                    step["artifact_id"].as_str().unwrap().to_owned(),
                    step["sha"].as_str().unwrap().to_owned(),
                ),
            };
            let sha = step.get("sha").and_then(Json::as_str).map_or(digest, str::to_owned);
            let request = CreateChat {
                operation_id: step["operation_id"].as_str().unwrap(),
                artifact_id: &artifact,
                expected_content_sha256: &sha,
                provider_id: "standin",
                model_id: "standin/narrator",
                user_name: step.get("user_name").and_then(Json::as_str),
            };
            Some(match create_chat_at(&storage, &request, now) {
                Ok(chat) => {
                    if !refs.chats.contains(&chat.chat_id) {
                        refs.chats.push(chat.chat_id.clone());
                    }
                    json!(["ok", chat_record(&chat)])
                }
                Err(error) => raised(&error),
            })
        }
        "open" => Some(
            match load_chat(&storage, &chat_of(step, refs)).and_then(|chat| chat_projection(&storage, &chat))
            {
                Ok(value) => json!(["ok", value]),
                Err(error) => raised(&error),
            },
        ),
        "catalog" => Some(match chat_catalog(&storage) {
            Ok(value) => json!(["ok", value]),
            Err(error) => raised(&error),
        }),
        "send" => {
            let chat_id = chat_of(step, refs);
            let given: Mutex<Vec<Json>> = Mutex::default();
            let plan = step["generate"].clone();
            let (storage_ref, chat_ref, now_ref) = (&storage, chat_id.as_str(), now.clone());
            let generate = |current: &CharacterChat,
                            _profile: &_,
                            messages: Vec<JsonMap>|
             -> ReplyFuture<'_, DomainError> {
                given.lock().unwrap().push(Json::Array(messages.into_iter().map(Json::Object).collect()));
                let plan = plan.clone();
                let count = json!(current.messages.len());
                let now = now_ref.clone();
                Box::pin(async move {
                    if let Some(message) = plan.get("fail").and_then(Json::as_str) {
                        return Err(DomainError::command_rejected_with(
                            message,
                            "character_chat_timeout",
                            Vec::new(),
                        ));
                    }
                    if plan.get("nested").is_some() {
                        let unused =
                            |_: &CharacterChat, _: &_, _: Vec<JsonMap>| -> ReplyFuture<'_, DomainError> {
                                Box::pin(async { Ok("unused".to_owned()) })
                            };
                        let text = json!("Again");
                        let inner = SendMessage {
                            chat_id: chat_ref,
                            operation_id: "nested",
                            text: Some(&text),
                            expected_message_count: Some(&count),
                        };
                        match send_message_at(storage_ref, &inner, &unused, &now).await {
                            Ok(_) => {}
                            Err(ChatFailure::Chat(error) | ChatFailure::Reply(error)) => return Err(error),
                        }
                    }
                    Ok(plan["reply"].as_str().unwrap_or_default().to_owned())
                })
            };
            let request = SendMessage {
                chat_id: &chat_id,
                operation_id: step["operation_id"].as_str().unwrap(),
                text: step.get("text"),
                expected_message_count: step.get("count"),
            };
            let outcome = match send_message_at(&storage, &request, &generate, now).await {
                Ok(chat) => {
                    record.insert("given".into(), Json::Array(given.lock().unwrap().clone()));
                    json!(["ok", chat_record(&chat)])
                }
                Err(ChatFailure::Chat(error) | ChatFailure::Reply(error)) => raised(&error),
            };
            Some(outcome)
        }
        "write" => {
            let path = base.join(step["path"].as_str().unwrap());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, step["text"].as_str().unwrap()).unwrap();
            None
        }
        "mkdir" => {
            std::fs::create_dir_all(base.join(step["path"].as_str().unwrap())).unwrap();
            None
        }
        "remove" => {
            remove(&base.join(step["path"].as_str().unwrap()));
            None
        }
        "remove_card" => {
            let artifact = &refs.cards[step["card"].as_u64().unwrap() as usize].0;
            std::fs::remove_dir_all(storage.join("character-profiles").join(artifact)).unwrap();
            None
        }
        "fill" => {
            let folder = storage.join("character-chats");
            std::fs::create_dir_all(&folder).unwrap();
            for index in 0..step["count"].as_u64().unwrap() {
                std::fs::write(folder.join(format!("character-chat-fill-{index:03}.json")), "{}").unwrap();
            }
            None
        }
        "write_chat" => {
            write_chat(&storage, step, refs);
            None
        }
        other => panic!("unknown op {other}"),
    };
    if let Some(outcome) = outcome {
        record.insert("outcome".into(), outcome);
    }
    record.insert("files".into(), files(&storage));
    mask(&Json::Object(record), base)
}

/// The Python record of a step, without the step itself.
fn expected(step: &Json) -> Json {
    let mut record = step.as_object().unwrap().clone();
    record.shift_remove("step");
    Json::Object(record)
}

#[tokio::test]
async fn character_chats_match_python() {
    let vectors = vectors();
    let mut failures = Vec::new();
    let mut steps = 0;
    for (name, script) in vectors["scripts"].as_object().unwrap() {
        let base: PathBuf =
            std::env::temp_dir().join(format!("sylvia-character-chat-rust-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let (mut refs, mut now) = (Refs::default(), "2026-11-30T00:00:00+00:00".to_owned());
        for (index, case) in script.as_array().unwrap().iter().enumerate() {
            steps += 1;
            let found = run_step(&base, &case["step"], &mut refs, &vectors["cards"], &mut now).await;
            let python =
                intended::expected("character_chat", &format!("{name}[{index}]"), &found, &expected(case));
            if found != python {
                let difference = sylvia_base::testing::json_difference(&found, &python);
                failures.push(format!(
                    "{name}[{index}] {}: {}",
                    case["step"]["op"],
                    difference.unwrap_or_default()
                ));
            }
        }
        let _ = std::fs::remove_dir_all(&base);
    }
    let pure = &vectors["pure"];
    for case in pure["persona"].as_array().unwrap() {
        let found = persona_prompt(&case["profile"], case["user_name"].as_str().unwrap());
        if found != case["prompt"].as_str().unwrap() {
            failures.push(format!("persona {}: differs", case["user_name"]));
        }
    }
    for case in pure["clean"].as_array().unwrap() {
        let found = clean_reply(case[0].as_str().unwrap(), case[1].as_str().unwrap());
        if found != case[2].as_str().unwrap() {
            failures.push(format!("clean {case}: rust {found:?}"));
        }
    }
    for case in pure["substitute"].as_array().unwrap() {
        let found = substitute(case[0].as_str().unwrap(), "Vela", "Mara");
        if found != case[1].as_str().unwrap() {
            failures.push(format!("substitute {case}: rust {found:?}"));
        }
    }
    let choices = pure["choices"].as_array().unwrap();
    for case in pure["models"].as_array().unwrap() {
        let found = match validate_model_choice(choices, case[0].as_str().unwrap(), case[1].as_str().unwrap())
        {
            Ok((provider, model)) => json!(["ok", [provider, model]]),
            Err(error) => raised(&error),
        };
        if found != case[2] {
            failures.push(format!("model {case}: rust {found}"));
        }
    }
    assert!(steps >= 160, "{steps} steps");
    assert!(failures.is_empty(), "{} differ: {:#?}", failures.len(), &failures[..failures.len().min(10)]);
    intended::assert_all_met("character_chat", 2);
}
