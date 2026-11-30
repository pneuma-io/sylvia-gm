//! Character chat file situations from `tests/test_character_chat.py` that no vector reaches
//! (lane 1 test audit, `docs/rust-port/test-audit/lane-1.md`, gap O):
//!
//! - a chat file another program briefly holds open is retried, and one held throughout fails
//!   with `PermissionError`, leaving the last saved chat and no temporary file
//!   (`test_a_briefly_locked_file_is_retried_and_a_failed_save_leaves_the_last_chat`, with a
//!   real lock where Python's test replaces `os.replace`: Python's replace then fails with
//!   `[WinError 5] Access is denied`, a `PermissionError`);
//! - a chat file held with no sharing at all reads as Python's `PermissionError: [Errno 13]
//!   Permission denied`, not as an `OSError` for the sharing violation;
//! - reads keep working while replies are saved (`test_reopen_reads_while_a_reply_is_saved`).

use serde_json::{json, Value as Json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use sylvia_app::character_chat::{
    chat_catalog, create_chat_at, load_chat, send_message_at, CharacterChat, ChatFailure, CreateChat,
    ReplyFuture, SendMessage,
};
use sylvia_app::character_profiles::save_character_profile;
use sylvia_base::JsonMap;
use sylvia_domain::error::DomainError;

const NOW: &str = "2026-11-30T00:00:00+00:00";

/// A fresh storage root holding the version 2 example card and one new chat with it. Each test
/// starts its chat under its own operation, so their chats (and busy slots) differ.
fn chat_with_card(name: &str) -> (PathBuf, CharacterChat) {
    let storage = Path::new(env!("CARGO_TARGET_TMPDIR")).join("audit-character-chat").join(name);
    let _ = std::fs::remove_dir_all(&storage);
    std::fs::create_dir_all(&storage).unwrap();
    let vectors: Json = serde_json::from_str(include_str!("vectors/character_chat_vectors.json")).unwrap();
    let card = vectors["cards"]["v2"].as_str().unwrap();
    let profile = save_character_profile(&storage, "card", card.as_bytes()).unwrap();
    let request = CreateChat {
        operation_id: name,
        artifact_id: &profile.artifact_id,
        expected_content_sha256: &profile.content_sha256,
        provider_id: "standin",
        model_id: "standin/narrator",
        user_name: None,
    };
    let chat = create_chat_at(&storage, &request, NOW).unwrap();
    (storage, chat)
}

async fn send(
    storage: &Path,
    chat_id: &str,
    operation_id: &str,
    text: &str,
    count: usize,
    reply: &'static str,
) -> Result<CharacterChat, ChatFailure<DomainError>> {
    let generate = |_: &CharacterChat, _: &_, _: Vec<JsonMap>| -> ReplyFuture<'_, DomainError> {
        Box::pin(async move { Ok(reply.to_owned()) })
    };
    let (text, count) = (json!(text), json!(count));
    let request =
        SendMessage { chat_id, operation_id, text: Some(&text), expected_message_count: Some(&count) };
    send_message_at(storage, &request, &generate, NOW).await
}

#[cfg(windows)]
fn temporary_files(storage: &Path) -> Vec<String> {
    std::fs::read_dir(storage.join("character-chats"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with('.') && name.ends_with(".tmp"))
        .collect()
}

/// Open the chat file the way a virus scanner does: others may read and write it, but not
/// delete or replace it.
#[cfg(windows)]
fn hold(path: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 0x1;
    const FILE_SHARE_WRITE: u32 = 0x2;
    std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).open(path).unwrap()
}

#[cfg(windows)]
#[test]
fn a_chat_file_held_without_sharing_reads_as_permission_denied() {
    use std::os::windows::fs::OpenOptionsExt;
    let (storage, chat) = chat_with_card("exclusive");
    let path = storage.join("character-chats").join(format!("{}.json", chat.chat_id));
    let file = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
    let error = load_chat(&storage, &chat.chat_id).unwrap_err();
    drop(file);
    assert_eq!(error.python_class(), "PermissionError");
    let name = sylvia_base::pystr::repr(&path.display().to_string());
    assert_eq!(error.message(), format!("[Errno 13] Permission denied: {name}"));
    let _ = std::fs::remove_dir_all(&storage);
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_briefly_locked_chat_file_is_retried_and_a_held_one_leaves_the_last_chat() {
    let (storage, chat) = chat_with_card("locked");
    let path = storage.join("character-chats").join(format!("{}.json", chat.chat_id));
    // Held for 120 ms: the second retry (after 50 + 100 ms) replaces the file.
    let (locked, released) = std::sync::mpsc::channel();
    let holder = {
        let path = path.clone();
        std::thread::spawn(move || {
            let file = hold(&path);
            locked.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(120));
            drop(file);
        })
    };
    released.recv().unwrap();
    let updated = send(&storage, &chat.chat_id, "a", "Hello", 1, "Hi.").await;
    holder.join().unwrap();
    let updated = match updated {
        Ok(updated) => updated,
        Err(ChatFailure::Chat(error) | ChatFailure::Reply(error)) => {
            panic!("a briefly locked file must be retried: {} {}", error.python_class(), error.message())
        }
    };
    assert_eq!(load_chat(&storage, &chat.chat_id).unwrap(), updated);
    // Held throughout: every retry fails, the last chat stays, no temporary file is left.
    let file = hold(&path);
    let failed = send(&storage, &chat.chat_id, "b", "Again", 3, "Hi again.").await;
    drop(file);
    match failed {
        Err(ChatFailure::Chat(error)) => {
            assert_eq!(error.python_class(), "PermissionError", "{}", error.message())
        }
        Err(ChatFailure::Reply(error)) => panic!("the reply did not fail: {}", error.message()),
        Ok(_) => panic!("a file held throughout cannot be replaced"),
    }
    assert_eq!(load_chat(&storage, &chat.chat_id).unwrap(), updated);
    assert!(temporary_files(&storage).is_empty(), "{:?}", temporary_files(&storage));
    let _ = std::fs::remove_dir_all(&storage);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reads_keep_working_while_replies_are_saved() {
    let (storage, chat) = chat_with_card("reads");
    let stop = Arc::new(AtomicBool::new(false));
    let reader = {
        let (storage, chat_id, stop) = (storage.clone(), chat.chat_id.clone(), Arc::clone(&stop));
        std::thread::spawn(move || {
            let mut failures = Vec::new();
            while !stop.load(Ordering::Relaxed) {
                if let Err(error) = chat_catalog(&storage) {
                    failures.push(format!("catalog: {}", error.message()));
                }
                if let Err(error) = load_chat(&storage, &chat_id) {
                    failures.push(format!("load: {}", error.message()));
                }
            }
            failures
        })
    };
    let mut current = chat.clone();
    for index in 0..15 {
        let outcome = send(
            &storage,
            &chat.chat_id,
            &format!("r{index}"),
            &format!("Line {index}"),
            current.messages.len(),
            "Noted.",
        )
        .await;
        current = match outcome {
            Ok(updated) => updated,
            Err(ChatFailure::Chat(error) | ChatFailure::Reply(error)) => {
                panic!("send {index}: {}", error.message())
            }
        };
    }
    stop.store(true, Ordering::Relaxed);
    let failures = reader.join().unwrap();
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(load_chat(&storage, &chat.chat_id).unwrap().messages.len(), 31);
    let _ = std::fs::remove_dir_all(&storage);
}
