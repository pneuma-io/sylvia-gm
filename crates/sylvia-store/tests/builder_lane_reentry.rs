//! A standalone Builder chat's owner lane (`builder-chat:<id>`) re-entered as Python's `RLock`
//! re-enters it (`lanes.rs`, case 4). `builder_session_work` holds the lane across a Builder
//! turn, and every `_session_campaign_work` user inside it takes the same lane again: the
//! message appends of `run_builder`, `persist_builder_turn`, `run_compaction` and
//! `handle_ingest_builder_sources`, and the others (reasoning, canonical references). On the
//! holding task they run at once; another task still waits for the lane until the holder lets
//! it go, and a re-entered lane released inside the turn does not release the holder's.
//! The first case is lane 1's B3b repro.

mod common;

use std::time::Duration;
use sylvia_base::JsonMap;
use sylvia_domain::session::SessionMessageKind;
use sylvia_store::lanes::builder_chat_lane;
use sylvia_store::{AuthorityStore, StoreHandle};

const PROMPT: Duration = Duration::from_secs(5);
const WAITING: Duration = Duration::from_millis(400);

async fn chat(name: &str) -> (StoreHandle, sylvia_store::handle::StoreThread) {
    let folder = common::work_folder(name);
    let path = folder.join("authority.sqlite3");
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    for session in ["chat", "other"] {
        let session = session.to_owned();
        handle
            .call(move |store| store.create_builder_chat(&session, "standin", "standin/model", "Chat"))
            .await
            .unwrap();
    }
    (handle, thread)
}

fn text(value: &str) -> JsonMap {
    let mut content = JsonMap::new();
    content.insert("text".into(), value.into());
    content
}

async fn messages(handle: &StoreHandle, session: &str) -> Vec<String> {
    handle
        .session_context(session)
        .await
        .unwrap()
        .messages
        .iter()
        .map(|message| message.message_id().to_owned())
        .collect()
}

async fn close(handle: StoreHandle, thread: sylvia_store::handle::StoreThread) {
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_append_inside_builder_session_work_runs_at_once() {
    // Lane 1's B3b repro: `run_builder` appends its input inside the held work.
    let (handle, thread) = chat("builder-reentry-append").await;
    let held = handle.builder_session_work("chat").await.unwrap();
    let appended = tokio::time::timeout(
        PROMPT,
        handle.append_agent_message("chat", "message-1", SessionMessageKind::User, &text("hello")),
    )
    .await;
    assert!(appended.is_ok(), "append_agent_message inside builder_session_work did not finish in 5 s");
    appended.unwrap().unwrap();
    // `persist_builder_turn` and compaction append more in the same turn.
    for (id, kind) in [("message-2", SessionMessageKind::Talk), ("message-3", SessionMessageKind::Evidence)] {
        tokio::time::timeout(PROMPT, handle.append_agent_message("chat", id, kind, &text(id)))
            .await
            .unwrap()
            .unwrap();
    }
    assert!(handle.lanes().owner.held_by_current_task(&builder_chat_lane("chat")));
    drop(held);
    assert!(!handle.lanes().owner.held_by_current_task(&builder_chat_lane("chat")));
    assert_eq!(messages(&handle, "chat").await, ["message-1", "message-2", "message-3"]);
    close(handle, thread).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn every_session_campaign_work_user_re_enters_on_the_holding_task() {
    let (handle, thread) = chat("builder-reentry-users").await;
    let held = handle.builder_session_work("chat").await.unwrap();
    tokio::time::timeout(PROMPT, handle.update_agent_session_reasoning("chat", None, None))
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(PROMPT, handle.append_session_canonical_references("chat", &[]))
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(PROMPT, handle.session_campaign_work("chat")).await.unwrap().unwrap();
    // `builder_session_work` itself nests (Python's `with self._lane(...)` is the same `RLock`).
    let nested = tokio::time::timeout(PROMPT, handle.builder_session_work("chat")).await.unwrap().unwrap();
    drop(nested);
    // Another chat's lane is a different lane: not held, taken and released as usual.
    tokio::time::timeout(
        PROMPT,
        handle.append_agent_message("other", "other-1", SessionMessageKind::User, &text("x")),
    )
    .await
    .unwrap()
    .unwrap();
    drop(held);
    close(handle, thread).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_task_waits_for_the_holder_even_after_a_re_entry() {
    let (handle, thread) = chat("builder-reentry-exclusion").await;
    let held = handle.builder_session_work("chat").await.unwrap();
    // A re-entered lane released inside the turn leaves the holder's lane held.
    handle.append_agent_message("chat", "inside", SessionMessageKind::User, &text("inside")).await.unwrap();
    let other = handle.clone();
    let mut waiting = tokio::spawn(async move {
        other.append_agent_message("chat", "outside", SessionMessageKind::User, &text("outside")).await
    });
    assert!(
        tokio::time::timeout(WAITING, &mut waiting).await.is_err(),
        "a spawned task re-entered the lane its parent holds"
    );
    // `spawn_blocking` is another task too.
    let blocking = handle.clone();
    let mut thread_wait = tokio::task::spawn_blocking(move || {
        blocking.lanes().owner.acquire_blocking(&builder_chat_lane("chat")).key().to_owned()
    });
    assert!(
        tokio::time::timeout(WAITING, &mut thread_wait).await.is_err(),
        "spawn_blocking re-entered the lane"
    );
    assert_eq!(messages(&handle, "chat").await, ["inside"]);
    drop(held);
    tokio::time::timeout(PROMPT, thread_wait).await.unwrap().unwrap();
    tokio::time::timeout(PROMPT, waiting).await.unwrap().unwrap().unwrap();
    assert_eq!(messages(&handle, "chat").await, ["inside", "outside"]);
    close(handle, thread).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_released_lane_is_no_longer_the_tasks_own() {
    let (handle, thread) = chat("builder-reentry-release").await;
    let lane = builder_chat_lane("chat");
    drop(handle.builder_session_work("chat").await.unwrap());
    assert!(!handle.lanes().owner.held_by_current_task(&lane));
    // Another task takes it; this task's reentrant take must wait, not borrow it.
    let other = handle.clone();
    let (taken, release) = (tokio::sync::oneshot::channel(), tokio::sync::oneshot::channel::<()>());
    let (taken_tx, taken_rx) = taken;
    let (release_tx, release_rx) = release;
    let holder = tokio::spawn(async move {
        let _held = other.builder_session_work("chat").await.unwrap();
        taken_tx.send(()).unwrap();
        release_rx.await.unwrap();
    });
    taken_rx.await.unwrap();
    assert!(!handle.lanes().owner.held_by_current_task(&lane));
    let registry = handle.lanes().owner.clone();
    let mut mine = Box::pin(registry.acquire_reentrant(&lane));
    assert!(tokio::time::timeout(WAITING, &mut mine).await.is_err(), "took a lane another task holds");
    release_tx.send(()).unwrap();
    holder.await.unwrap();
    let guard = tokio::time::timeout(PROMPT, mine).await.unwrap();
    assert!(handle.lanes().owner.held_by_current_task(&lane));
    drop(guard);
    close(handle, thread).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_spawned_task_re_enters_its_own_lane_and_not_its_parents() {
    // The owner runs each command on a spawned task: the holder there is the task, not a thread.
    let (handle, thread) = chat("builder-reentry-spawned").await;
    let lane = builder_chat_lane("chat");
    let worker = handle.clone();
    tokio::time::timeout(
        PROMPT,
        tokio::spawn(async move {
            let held = worker.builder_session_work("chat").await.unwrap();
            for index in 0..3 {
                // Yield between appends, so the task may move between worker threads.
                tokio::task::yield_now().await;
                worker
                    .append_agent_message(
                        "chat",
                        &format!("task-{index}"),
                        SessionMessageKind::User,
                        &text("x"),
                    )
                    .await
                    .unwrap();
            }
            assert!(worker.lanes().owner.held_by_current_task(&builder_chat_lane("chat")));
            drop(held);
        }),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(!handle.lanes().owner.held_by_current_task(&lane));
    assert_eq!(messages(&handle, "chat").await, ["task-0", "task-1", "task-2"]);
    close(handle, thread).await;
}
