//! The owner's session operations that hold the owner's lanes or campaign work: a session's
//! context, reasoning updates, and the session campaign work they run under.

use crate::authority_store::AuthorityStore;
use crate::error::{command_rejected, StoreResult};
use crate::handle::StoreHandle;
use crate::json_text::json_string;
use crate::lanes::builder_chat_lane;
use crate::rows::{named_rows, parse, Named};
use crate::work::{CampaignWorkGuard, SaveLeave, YieldingWork};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{LifecycleState, WriterRole};
use sylvia_domain::session::{
    SessionContext, SessionMessage, SessionMessageKind, SessionRecord, SessionStatus,
};

impl AuthorityStore {
    /// The lifecycle campaign work is admitted against; a missing campaign is refused (see
    /// [`crate::work`]).
    pub fn campaign_lifecycle(&self, campaign_id: &str) -> StoreResult<LifecycleState> {
        let connection = self.connect()?;
        let (columns, rows) = named_rows(
            &connection,
            "SELECT lifecycle FROM campaigns WHERE campaign_id = ?",
            &[&campaign_id],
        )?;
        let Some(values) = rows.into_iter().next() else {
            return Err(command_rejected("Campaign is unavailable: missing or purged"));
        };
        parse(
            &Named { columns: &columns, values }.text("lifecycle")?,
            LifecycleState::parse,
            "LifecycleState",
        )
    }
}

/// What session campaign work holds: a Builder chat's owner lane, or campaign work.
pub enum SessionWork {
    BuilderChat(crate::lanes::LaneGuard),
    Campaign(CampaignWorkGuard),
}

impl StoreHandle {
    /// The store's session and messages.
    async fn raw_context(&self, session_id: &str) -> StoreResult<SessionContext> {
        let session_id = session_id.to_owned();
        self.call(move |store| store.session_context(&session_id)).await
    }

    /// The session's evidence messages of these content kinds
    /// ([`AuthorityStore::session_evidence_of_kinds`]).
    pub async fn session_evidence_of_kinds(
        &self,
        session_id: &str,
        content_kinds: &[&str],
    ) -> StoreResult<Vec<SessionMessage>> {
        let _operation = self.operation()?;
        let session_id = session_id.to_owned();
        let kinds: Vec<String> = content_kinds.iter().map(|kind| (*kind).to_owned()).collect();
        self.call(move |store| {
            let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
            store.session_evidence_of_kinds(&session_id, &kinds)
        })
        .await
    }

    /// [`AuthorityStore::last_message_sequence`].
    pub async fn last_message_sequence(&self, session_id: &str) -> StoreResult<i64> {
        let _operation = self.operation()?;
        let session_id = session_id.to_owned();
        self.call(move |store| store.last_message_sequence(&session_id)).await
    }

    /// The store's session without its messages, for the checks that read only the session.
    pub async fn session_record(&self, session_id: &str) -> StoreResult<SessionRecord> {
        let session_id = session_id.to_owned();
        self.call(move |store| store.session_record(&session_id)).await
    }

    /// The session's context, with the latest Creation Subflow link enriched with its parent's
    /// interview transcript.
    pub async fn session_context(&self, session_id: &str) -> StoreResult<SessionContext> {
        let _operation = self.operation()?;
        let context = self.raw_context(session_id).await?;
        self.with_interview(context).await
    }

    /// The session's chat as a reply reads it: [`StoreHandle::session_context`] without the copies
    /// of what each request sent.
    pub async fn session_chat(&self, session_id: &str) -> StoreResult<SessionContext> {
        let _operation = self.operation()?;
        let context = self.chat_after(session_id, Vec::new()).await?;
        self.with_interview(context).await
    }

    /// [`StoreHandle::session_chat`] now, given the same chat read earlier: only the messages saved
    /// since are read.
    pub async fn session_context_since(&self, earlier: SessionContext) -> StoreResult<SessionContext> {
        let _operation = self.operation()?;
        let SessionContext { session, messages } = earlier;
        let context = self.chat_after(session.session_id(), messages).await?;
        self.with_interview(context).await
    }

    /// The chat that begins with `messages`, read earlier.
    async fn chat_after(
        &self,
        session_id: &str,
        mut messages: Vec<SessionMessage>,
    ) -> StoreResult<SessionContext> {
        let session_id = session_id.to_owned();
        let read_to = messages.last().map_or(-1, SessionMessage::sequence);
        let (session, added) =
            self.call(move |store| store.session_messages_after(&session_id, read_to)).await?;
        messages.extend(added);
        Ok(SessionContext { session, messages })
    }

    /// The context with its latest Creation Subflow link enriched.
    async fn with_interview(&self, context: SessionContext) -> StoreResult<SessionContext> {
        if context.session.campaign_id().is_none() {
            return Ok(context);
        }
        let Some(link) = context
            .messages
            .iter()
            .rev()
            .find(|message| {
                message.kind() == SessionMessageKind::Evidence
                    && message.content().get("kind") == Some(&Json::String("creation_subflow_link".into()))
            })
            .cloned()
        else {
            return Ok(context);
        };
        let (Some(Json::String(parent_session_id)), Some(Json::Array(transcript_ids))) =
            (link.content().get("parent_session_id"), link.content().get("transcript_message_ids"))
        else {
            return Err(command_rejected("Creation Subflow transcript reference is invalid"));
        };
        let parent = self.raw_context(parent_session_id).await?;
        let mut transcript = Vec::new();
        for message_id in transcript_ids {
            let wanted = json_string(message_id)?;
            let source = parent.messages.iter().rev().find(|message| message.message_id() == wanted);
            let Some(source) = source.filter(|source| {
                matches!(source.kind(), SessionMessageKind::Talk | SessionMessageKind::User)
            }) else {
                return Err(command_rejected("Creation Subflow transcript source is unavailable"));
            };
            let content = match source.content().get("text") {
                None => String::new(),
                Some(text) => json_string(text)?,
            };
            let mut item = JsonMap::new();
            item.insert("source_message_id".into(), source.message_id().into());
            item.insert(
                "role".into(),
                if source.kind() == SessionMessageKind::Talk { "assistant" } else { "user" }.into(),
            );
            item.insert("content".into(), content.into());
            transcript.push(Json::Object(item));
        }
        let mut content = link.content().clone();
        content.insert("interview_transcript".into(), Json::Array(transcript));
        let enriched = SessionMessage::new(
            link.session_id().to_owned(),
            link.sequence(),
            link.message_id().to_owned(),
            link.kind(),
            &Json::Object(content),
            link.canonical_sequence(),
        )?;
        let messages = context
            .messages
            .into_iter()
            .map(|message| if message.message_id() == link.message_id() { enriched.clone() } else { message })
            .collect();
        Ok(SessionContext { session: context.session, messages })
    }

    /// A campaign-less Builder chat's owner lane, or the session campaign's work, each re-checked
    /// against the session after it is held. The chat's lane is re-entered when this task already
    /// holds it (`builder_session_work` around a Builder turn; [`crate::lanes`], case 4).
    pub async fn session_campaign_work(&self, session_id: &str) -> StoreResult<SessionWork> {
        let initial = self.session_record(session_id).await?;
        match initial.campaign_id() {
            None => {
                let guard = self.lanes().owner.acquire_reentrant(&builder_chat_lane(session_id)).await;
                let current = self.session_record(session_id).await?;
                if current.campaign_id().is_some() {
                    return Err(command_rejected("Builder chat campaign association changed"));
                }
                Ok(SessionWork::BuilderChat(guard))
            }
            Some(campaign_id) => {
                let campaign_id = campaign_id.to_owned();
                let guard = self
                    .lanes()
                    .work
                    .begin(&campaign_id, || {
                        let campaign_id = campaign_id.clone();
                        async move { self.call(move |store| store.campaign_lifecycle(&campaign_id)).await }
                    })
                    .await?;
                let current = self.session_record(session_id).await?;
                if current.campaign_id() != Some(campaign_id.as_str()) {
                    return Err(command_rejected("Agent session campaign identity changed"));
                }
                Ok(SessionWork::Campaign(guard))
            }
        }
    }

    /// The session's campaign work, then the reasoning update under the session lane.
    pub async fn update_agent_session_reasoning(
        &self,
        session_id: &str,
        effort: Option<&str>,
        once: Option<&str>,
    ) -> StoreResult<SessionRecord> {
        let _operation = self.operation()?;
        let _work = self.session_campaign_work(session_id).await?;
        let _session = self.lanes().sessions.acquire(session_id).await;
        let (session_id, effort, once) =
            (session_id.to_owned(), effort.map(str::to_owned), once.map(str::to_owned));
        self.call(move |store| {
            store.update_agent_session_reasoning(&session_id, effort.as_deref(), once.as_deref())
        })
        .await
    }
}

/// One live session operation's admission (`agent_session_work`, `builder_session_work`): the
/// session's context, read again once the work was held, kept with the work until it drops.
pub struct HeldSession {
    pub context: SessionContext,
    _work: SessionWork,
    _operation: crate::owner_lifecycle::OperationGuard,
}

impl HeldSession {
    /// The context by itself, and what keeps the work held until it drops.
    pub fn split(self) -> (SessionContext, impl Send) {
        (self.context, (self._work, self._operation))
    }
}

/// A DM session's operation that gives way to the player ([`crate::work`]): its context, read once the
/// work was registered.
pub struct YieldingSession {
    pub context: SessionContext,
    pub work: YieldingWork,
    pub operation: crate::owner_lifecycle::OperationGuard,
}

impl StoreHandle {
    /// The campaign's work, refused as campaign work admission refuses it.
    async fn campaign_work(&self, campaign_id: &str) -> StoreResult<CampaignWorkGuard> {
        let owned = campaign_id.to_owned();
        self.lanes()
            .work
            .begin(campaign_id, || {
                let campaign_id = owned.clone();
                async move { self.call(move |store| store.campaign_lifecycle(&campaign_id)).await }
            })
            .await
    }

    /// A DM session's operation under its campaign's work, while the session is active and still
    /// its campaign's writer.
    pub async fn agent_session_work(&self, session_id: &str) -> StoreResult<HeldSession> {
        let operation = self.operation()?;
        let initial = self.session_record(session_id).await?;
        let Some(campaign_id) = initial.campaign_id().map(str::to_owned) else {
            return Err(command_rejected("DM sessions require campaign authority"));
        };
        let work = self.campaign_work(&campaign_id).await?;
        let context = self.writing_context(session_id, &campaign_id, None).await?;
        Ok(HeldSession { context, _work: SessionWork::Campaign(work), _operation: operation })
    }

    /// [`Self::agent_session_work`] for work that gives way: a player's action, or a change of the
    /// campaign's rules or lifecycle, calls `stop`. `None` while one of those is under way. Given
    /// the session's chat read `earlier`, only the messages saved since are read.
    pub async fn agent_session_yielding_work(
        &self,
        session_id: &str,
        earlier: Option<SessionContext>,
        stop: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> StoreResult<Option<YieldingSession>> {
        let operation = self.operation()?;
        let initial = self.session_record(session_id).await?;
        let Some(campaign_id) = initial.campaign_id().map(str::to_owned) else {
            return Err(command_rejected("DM sessions require campaign authority"));
        };
        let read = campaign_id.clone();
        let lifecycle = || async move { self.call(move |store| store.campaign_lifecycle(&read)).await };
        let Some(work) = self.lanes().work.begin_yielding(&campaign_id, lifecycle, stop).await? else {
            return Ok(None);
        };
        let context = self.writing_context(session_id, &campaign_id, earlier).await?;
        Ok(Some(YieldingSession { context, work, operation }))
    }

    /// The session's context, while it is active and still its campaign's writer.
    async fn writing_context(
        &self,
        session_id: &str,
        campaign_id: &str,
        earlier: Option<SessionContext>,
    ) -> StoreResult<SessionContext> {
        let earlier = earlier.filter(|earlier| earlier.session.fields().session_id == session_id);
        let read = earlier.map_or_else(Vec::new, |earlier| earlier.messages);
        let context = self.chat_after(session_id, read).await?;
        if context.session.campaign_id() != Some(campaign_id) {
            return Err(command_rejected("Agent session campaign identity changed"));
        }
        if context.session.fields().status != SessionStatus::Active {
            return Err(command_rejected("Agent session is not active"));
        }
        let id = campaign_id.to_owned();
        let writer = self.call(move |store| store.campaign_head(&id)).await?.state.writer;
        if writer != context.session.role() {
            return Err(command_rejected("Agent session no longer holds campaign writer authority"));
        }
        Ok(context)
    }

    /// One active Builder session's operation, under a standalone chat's owner lane (re-entrant on
    /// the holding task) or its campaign's work.
    pub async fn builder_session_work(&self, session_id: &str) -> StoreResult<HeldSession> {
        let operation = self.operation()?;
        let initial = self.session_record(session_id).await?;
        let check = |context: &SessionContext| -> StoreResult<()> {
            if context.session.fields().status != SessionStatus::Active {
                return Err(command_rejected("Agent session is not active"));
            }
            if context.session.role() != WriterRole::Builder {
                return Err(command_rejected("Full Builder tools require a Builder session"));
            }
            Ok(())
        };
        match initial.campaign_id().map(str::to_owned) {
            None => {
                let guard = self.lanes().owner.acquire_reentrant(&builder_chat_lane(session_id)).await;
                let context = self.raw_context(session_id).await?;
                if context.session.campaign_id().is_some() {
                    return Err(command_rejected("Builder chat campaign association changed"));
                }
                check(&context)?;
                Ok(HeldSession { context, _work: SessionWork::BuilderChat(guard), _operation: operation })
            }
            Some(campaign_id) => {
                let work = self.campaign_work(&campaign_id).await?;
                let context = self.raw_context(session_id).await?;
                if context.session.campaign_id() != Some(campaign_id.as_str()) {
                    return Err(command_rejected("Agent session campaign identity changed"));
                }
                check(&context)?;
                Ok(HeldSession { context, _work: SessionWork::Campaign(work), _operation: operation })
            }
        }
    }

    /// Steering-bound prose for an active Builder or DM session, under its session lane but without
    /// its campaign work (the live operation already holds that). Only safe prose and steering are
    /// accepted.
    pub async fn append_live_steering_message(
        &self,
        session_id: &str,
        message_id: &str,
        kind: SessionMessageKind,
        content: &JsonMap,
    ) -> StoreResult<SessionMessage> {
        let _operation = self.operation()?;
        if !matches!(
            kind,
            SessionMessageKind::SafeThink | SessionMessageKind::Talk | SessionMessageKind::Steering
        ) {
            return Err(sylvia_domain::DomainError::type_error(
                "Live steering persistence only accepts safe prose or steering",
            )
            .into());
        }
        let session = self.session_record(session_id).await?;
        if session.fields().status != SessionStatus::Active {
            return Err(command_rejected("Agent session is not active"));
        }
        if !matches!(session.role(), WriterRole::Builder | WriterRole::Dm) {
            return Err(command_rejected("Live steering requires an agent writer session"));
        }
        let _session = self.lanes().sessions.acquire(session_id).await;
        let (session_id, message_id, content) =
            (session_id.to_owned(), message_id.to_owned(), content.clone());
        self.call(move |store| store.append_agent_message(&session_id, &message_id, kind, &content, None))
            .await
    }

    /// One evidence message of work that gives way, under the session lane. The `leave` it is saved by keeps
    /// the player's actions and the campaign's changes waiting until it is saved, so it takes no campaign
    /// work, which would turn the player's buttons off.
    pub async fn append_yielding_message(
        &self,
        leave: SaveLeave,
        session_id: &str,
        message_id: &str,
        content: &JsonMap,
    ) -> StoreResult<SessionMessage> {
        let _operation = self.operation()?;
        let _session = self.lanes().sessions.acquire(session_id).await;
        let (session_id, message_id, content) =
            (session_id.to_owned(), message_id.to_owned(), content.clone());
        let kind = SessionMessageKind::Evidence;
        let saved = self
            .call(move |store| store.append_agent_message(&session_id, &message_id, kind, &content, None))
            .await;
        drop(leave);
        saved
    }

    /// The session's campaign work, then one canonical reference per event under the session lane.
    pub async fn append_session_canonical_references(
        &self,
        session_id: &str,
        events: &[sylvia_domain::authority::CanonicalEvent],
    ) -> StoreResult<Vec<SessionMessage>> {
        let _operation = self.operation()?;
        let _work = self.session_campaign_work(session_id).await?;
        let _session = self.lanes().sessions.acquire(session_id).await;
        let (session_id, events) = (session_id.to_owned(), events.to_vec());
        self.call(move |store| store.append_canonical_references(&session_id, &events)).await
    }

    /// Stop or resume an idle standalone Builder chat, refused while its lane is busy rather than
    /// waiting.
    pub async fn set_builder_chat_archived(
        &self,
        session_id: &str,
        archived: bool,
    ) -> StoreResult<sylvia_domain::session::BuilderChatRecord> {
        let Some(_lane) = self.lanes().owner.try_acquire(&builder_chat_lane(session_id)) else {
            return Err(crate::error::rejected(
                "Finish or stop this Builder's work before archiving it",
                "builder_chat_work_in_progress",
            ));
        };
        let _operation = self.operation()?;
        let session = self.session_record(session_id).await?;
        if session.campaign_id().is_some() {
            return Err(command_rejected("Archive the campaign to archive its Interview or Builder"));
        }
        let status = session.fields().status;
        if !matches!(status, SessionStatus::Active | SessionStatus::Stopped) {
            return Err(command_rejected("Resolve this Builder's session state before archiving it"));
        }
        let target = if archived { SessionStatus::Stopped } else { SessionStatus::Active };
        if status != target {
            let id = session_id.to_owned();
            if archived {
                // The status update, under the session lane.
                let _session = self.lanes().sessions.acquire(session_id).await;
                self.call(move |store| store.update_agent_session_status(&id, target)).await?;
            } else {
                self.call(move |store| store.resume_agent_session(&id)).await?;
            }
        }
        let id = session_id.to_owned();
        let chats = self.call(|store| store.builder_chat_index()).await?;
        chats
            .into_iter()
            .find(|chat| chat.session().session_id() == id)
            .ok_or_else(|| crate::error::StoreError::Other("StopIteration".into()))
    }

    pub async fn append_private_provider_record(
        &self,
        record: &sylvia_domain::provider_records::ProviderPrivateRecord,
    ) -> StoreResult<()> {
        let _operation = self.operation()?;
        let record = record.clone();
        self.call(move |store| store.append_private_provider_record(&record)).await
    }

    pub async fn finish_private_provider_attempt(
        &self,
        session_id: &str,
        attempt_id: &str,
        completed: bool,
    ) -> StoreResult<()> {
        let _operation = self.operation()?;
        let (session_id, attempt_id) = (session_id.to_owned(), attempt_id.to_owned());
        self.call(move |store| store.finish_private_provider_attempt(&session_id, &attempt_id, completed))
            .await
    }
}

impl StoreHandle {
    /// Under the session's campaign work, the session stopped under its session lane. A question the
    /// rules left open doesn't hold the player here: it stays saved with its TURN
    /// (`Store::stop_turn`), to be answered once the session is resumed. The answer is the stopped
    /// session.
    pub async fn stop_agent_session(&self, session_id: &str) -> StoreResult<SessionRecord> {
        let _operation = self.operation()?;
        let _work = self.session_campaign_work(session_id).await?;
        let _session = self.lanes().sessions.acquire(session_id).await;
        let id = session_id.to_owned();
        self.call(move |store| store.update_agent_session_status(&id, SessionStatus::Stopped)).await
    }
}
