//! The journal and native records a session has saved, as one provider round's ledger sees them.
//!
//! They hold the conversation as it was sent, in every journal the session has had, so late in a
//! long campaign they are most of the chat. A ledger keeps its journal in memory and asks for them
//! only to start one: a new ledger's first, another context's, and a fresh one that carries over the
//! mechanics already read. Only then are they read, as they were when the round began.

use crate::context_ledger::{JOURNAL_KIND, NATIVE_KIND};
use crate::owner_port::OpeningReads;
use serde_json::Value as Json;
use std::future::Future;
use std::sync::{Arc, OnceLock, Weak};
use sylvia_domain::session::{SessionContext, SessionMessage, SessionMessageKind};

/// The journal and native records among a session's saved messages: evidence only.
fn journal_records(messages: &[SessionMessage]) -> Vec<Json> {
    messages
        .iter()
        .filter(|message| message.kind() == SessionMessageKind::Evidence)
        .filter(|message| {
            matches!(message.content().get("kind").and_then(Json::as_str), Some(JOURNAL_KIND | NATIVE_KIND))
        })
        .map(|message| Json::Object(message.content().clone()))
        .collect()
}

pub(super) struct SavedRecords {
    records: OnceLock<Vec<Json>>,
    /// Weak, as the round's hooks are kept after it and must not keep the owner's store open.
    owner: Weak<dyn OpeningReads>,
    session_id: String,
    /// The session's last saved message when the round began.
    through: i64,
    /// The request's own history, which stands in when the owner can't read the records.
    history: Arc<SessionContext>,
}

impl SavedRecords {
    /// The records for a round that begins now. They are read here when the ledger is about to ask
    /// for them (`needed`), and when the owner can't say how far the chat goes.
    pub(super) async fn begin(
        owner: &Arc<dyn OpeningReads>,
        session_id: &str,
        history: &Arc<SessionContext>,
        needed: bool,
    ) -> Self {
        let through =
            if needed { None } else { owner.last_message_sequence(session_id).await.unwrap_or(None) };
        let saved = Self {
            records: OnceLock::new(),
            owner: Arc::downgrade(owner),
            session_id: session_id.to_owned(),
            through: through.unwrap_or(i64::MAX),
            history: Arc::clone(history),
        };
        if through.is_none() {
            let _ = saved.records.set(saved.read(owner.as_ref()).await);
        }
        saved
    }

    /// The records, read once for the round.
    pub(super) fn get(&self) -> Vec<Json> {
        self.records
            .get_or_init(|| match self.owner.upgrade() {
                Some(owner) => wait_for(self.read(owner.as_ref())),
                None => journal_records(&self.history.messages),
            })
            .clone()
    }

    /// The owner's saved session, not the request's history view: a Retry's view leaves out the
    /// failed attempt's evidence, its journal records among them.
    async fn read(&self, owner: &dyn OpeningReads) -> Vec<Json> {
        match owner.session_evidence(&self.session_id, &[JOURNAL_KIND, NATIVE_KIND]).await {
            Ok(mut messages) => {
                messages.retain(|message| message.sequence() <= self.through);
                journal_records(&messages)
            }
            Err(_) => journal_records(&self.history.messages),
        }
    }
}

/// Waits for a read from the ledger's steps, which are synchronous. The read runs on a thread of its
/// own, so any runtime will do; one with several workers goes on with its other work meanwhile.
fn wait_for<T: Send>(read: impl Future<Output = T> + Send) -> T {
    let runtime = tokio::runtime::Handle::current();
    let wait = || std::thread::scope(|scope| scope.spawn(|| runtime.block_on(read)).join());
    let read = match runtime.runtime_flavor() {
        tokio::runtime::RuntimeFlavor::MultiThread => tokio::task::block_in_place(wait),
        _ => wait(),
    };
    read.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Mutex, PoisonError};
    use sylvia_base::{CodedError, CodedResult, JsonMap};
    use sylvia_domain::authority::{
        CampaignConstructionBasis, CampaignDisplaySnapshot, CampaignSnapshot, CanonicalReplay,
        ModelDecisionBoundary, WriterRole,
    };
    use sylvia_domain::session::{SessionRecord, SessionRecordFields, SessionStatus};
    use sylvia_provider::BoxFuture;

    const SESSION: &str = "session-1";

    /// An owner of one chat, which counts how often its messages are read.
    #[derive(Default)]
    struct Chat {
        messages: Mutex<Vec<SessionMessage>>,
        reads: AtomicUsize,
        refuses: AtomicBool,
        /// It can't say how far the chat goes without reading it.
        no_last: bool,
    }

    impl Chat {
        fn of(saved: &[&str]) -> Self {
            let chat = Self::default();
            for text in saved {
                chat.save(text);
            }
            chat
        }

        /// Saves a journal record, native ones and another kind of evidence between them.
        fn save(&self, text: &str) {
            let mut messages = self.messages.lock().unwrap_or_else(PoisonError::into_inner);
            for kind in [JOURNAL_KIND, "working_context_checkpoint", NATIVE_KIND] {
                let next = i64::try_from(messages.len()).unwrap() + 1;
                messages.push(record(next, kind, text));
            }
        }

        fn reads(&self) -> usize {
            self.reads.load(Ordering::Relaxed)
        }
    }

    fn record(sequence: i64, kind: &str, text: &str) -> SessionMessage {
        let content = json!({"kind": kind, "text": text});
        let id = format!("message-{sequence}");
        SessionMessage::new(SESSION, sequence, id, SessionMessageKind::Evidence, &content, None).unwrap()
    }

    /// The records of these saves, as the ledger takes them.
    fn records(saved: &[&str]) -> Vec<Json> {
        let kinds = |text: &&str| [JOURNAL_KIND, NATIVE_KIND].map(|kind| json!({"kind": kind, "text": text}));
        saved.iter().flat_map(kinds).collect()
    }

    fn session() -> SessionRecord {
        SessionRecord::new(SessionRecordFields {
            session_id: SESSION.into(),
            campaign_id: Some("campaign-1".into()),
            role: WriterRole::Dm,
            provider_id: "provider".into(),
            model_id: "model".into(),
            status: SessionStatus::Active,
            parent_session_id: None,
            selected_skill: None,
            scope: Vec::new(),
            reasoning_effort: None,
            reasoning_effort_once: None,
        })
        .unwrap()
    }

    /// A request's own history, with one record that no saved chat here has.
    fn history() -> Arc<SessionContext> {
        let messages = vec![record(1, JOURNAL_KIND, "history")];
        Arc::new(SessionContext { session: session(), messages })
    }

    #[test]
    fn only_saved_evidence_of_the_journal_kinds_is_read() {
        let saved = |sequence: i64, kind: SessionMessageKind, record_kind: &str| {
            SessionMessage::new(
                SESSION,
                sequence,
                format!("message-{sequence}"),
                kind,
                &json!({"kind": record_kind}),
                None,
            )
            .unwrap()
        };
        let messages = [
            saved(1, SessionMessageKind::Evidence, JOURNAL_KIND),
            saved(2, SessionMessageKind::Evidence, NATIVE_KIND),
            saved(3, SessionMessageKind::Evidence, "working_context_checkpoint"),
            saved(4, SessionMessageKind::Talk, JOURNAL_KIND),
        ];
        let read: Vec<Json> = journal_records(&messages);
        assert_eq!(read, vec![json!({"kind": JOURNAL_KIND}), json!({"kind": NATIVE_KIND})]);
    }

    fn from_history() -> Vec<Json> {
        vec![json!({"kind": JOURNAL_KIND, "text": "history"})]
    }

    /// The records of a round of `chat`; the handle to the chat goes when it does.
    async fn begin(chat: &Arc<Chat>, needed: bool) -> SavedRecords {
        let owner = Arc::clone(chat) as Arc<dyn OpeningReads>;
        SavedRecords::begin(&owner, SESSION, &history(), needed).await
    }

    impl OpeningReads for Chat {
        fn session_context<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<SessionContext>> {
            assert_eq!(session_id, SESSION);
            self.reads.fetch_add(1, Ordering::Relaxed);
            Box::pin(async move {
                // The read is not ready at once, as a store's is not.
                tokio::task::yield_now().await;
                if self.refuses.load(Ordering::Relaxed) {
                    return Err(CodedError::new("internal_error", "The chat can't be read"));
                }
                let messages = self.messages.lock().unwrap_or_else(PoisonError::into_inner).clone();
                Ok(SessionContext { session: session(), messages })
            })
        }
        fn last_message_sequence<'a>(&'a self, _: &'a str) -> BoxFuture<'a, CodedResult<Option<i64>>> {
            let last = self.messages.lock().unwrap_or_else(PoisonError::into_inner).last().cloned();
            let last = last.map_or(0, |message| message.sequence());
            Box::pin(async move { Ok((!self.no_last).then_some(last)) })
        }
        fn model_context_owner<'a>(&'a self, _: &'a str) -> BoxFuture<'a, CodedResult<Option<JsonMap>>> {
            unreachable!("the saved records don't read it")
        }
        fn player_action_context<'a>(&'a self, _: &'a str) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>> {
            unreachable!("the saved records don't read it")
        }
        fn player_action_response_context<'a>(
            &'a self,
            _: &'a str,
            _: &'a JsonMap,
        ) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>> {
            unreachable!("the saved records don't read it")
        }
        fn action_sequence_response_results<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
        ) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>> {
            unreachable!("the saved records don't read it")
        }
        fn canonical_replay<'a>(&'a self, _: &'a str, _: i64) -> BoxFuture<'a, CodedResult<CanonicalReplay>> {
            unreachable!("the saved records don't read it")
        }
        fn ruleset_gm_operating_guide<'a>(
            &'a self,
            _: &'a str,
        ) -> BoxFuture<'a, CodedResult<Option<String>>> {
            unreachable!("the saved records don't read it")
        }
        fn model_context_snapshot<'a>(
            &'a self,
            _: &'a str,
        ) -> BoxFuture<'a, CodedResult<(CampaignDisplaySnapshot, Option<ModelDecisionBoundary>)>> {
            unreachable!("the saved records don't read it")
        }
        fn campaign_knowledge_catalog<'a>(&'a self, _: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>> {
            unreachable!("the saved records don't read it")
        }
        fn package_text_file<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
            _: &'a str,
            _: &'a str,
            _: i64,
        ) -> BoxFuture<'a, CodedResult<String>> {
            unreachable!("the saved records don't read it")
        }
        fn snapshot<'a>(&'a self, _: &'a str) -> BoxFuture<'a, CodedResult<CampaignSnapshot>> {
            unreachable!("the saved records don't read it")
        }
        fn campaign_construction_basis<'a>(
            &'a self,
            _: &'a str,
        ) -> BoxFuture<'a, CodedResult<CampaignConstructionBasis>> {
            unreachable!("the saved records don't read it")
        }
    }

    /// Asked for late, on either kind of runtime: what the round began with, read once.
    async fn late_records_are_those_the_round_began_with() {
        let chat = Arc::new(Chat::of(&["first", "second"]));
        let early = begin(&chat, true).await;
        assert_eq!((early.get(), chat.reads()), (records(&["first", "second"]), 1), "read as it began");
        let late = begin(&chat, false).await;
        assert_eq!(chat.reads(), 1, "not read before they are asked for");
        chat.save("third");
        assert_eq!(late.get(), early.get(), "a record saved since the round began is left out");
        assert_eq!(late.get(), early.get());
        assert_eq!(chat.reads(), 2, "read once for the round");
        assert_eq!(begin(&chat, false).await.get(), records(&["first", "second", "third"]), "the next round");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn late_records_are_those_the_round_began_with_on_worker_threads() {
        late_records_are_those_the_round_began_with().await;
    }

    #[tokio::test]
    async fn late_records_are_those_the_round_began_with_on_one_thread() {
        late_records_are_those_the_round_began_with().await;
    }

    #[tokio::test]
    async fn a_round_that_asks_for_no_records_reads_none() {
        let chat = Arc::new(Chat::of(&["first"]));
        drop(begin(&chat, false).await);
        assert_eq!(chat.reads(), 0);
    }

    #[tokio::test]
    async fn a_chat_with_nothing_saved_gives_nothing_saved_later() {
        let chat = Arc::new(Chat::default());
        let round = begin(&chat, false).await;
        chat.save("first");
        assert_eq!(round.get(), Vec::<Json>::new());
    }

    #[tokio::test]
    async fn an_owner_that_cannot_say_how_far_the_chat_goes_is_read_at_once() {
        let chat = Arc::new(Chat { no_last: true, ..Chat::of(&["first"]) });
        let round = begin(&chat, false).await;
        chat.save("second");
        assert_eq!((round.get(), chat.reads()), (records(&["first"]), 1));
    }

    /// The request's own history stands in, whenever the records are read.
    #[tokio::test]
    async fn records_that_cannot_be_read_come_from_the_requests_history() {
        let chat = Arc::new(Chat::of(&["first"]));
        let late = begin(&chat, false).await;
        chat.refuses.store(true, Ordering::Relaxed);
        assert_eq!(late.get(), from_history(), "refused when asked for");
        assert_eq!(begin(&chat, true).await.get(), from_history(), "refused as the round began");
        let round = begin(&chat, false).await;
        drop(chat);
        assert_eq!(round.get(), from_history(), "the owner is gone");
    }
}
