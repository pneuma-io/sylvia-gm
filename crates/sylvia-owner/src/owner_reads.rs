//! The application owner's reads, as the GM request assembly and preflight call them:
//! `sylvia_agent::owner_port::OpeningReads` over the store handle, with the further
//! reads the guided-start preflight makes (`campaign_index`, the admin full audit state,
//! `campaign_knowledge_catalog_for_plan`, `catalog`).
//!
//! It lives here because `sylvia-app` (the reads) and `sylvia-agent` (the traits) do not depend
//! on each other. A store failure is the owner's coded error, as a handler's is.

use sylvia_agent::owner_port::OpeningReads;
use sylvia_agent::stateless_mcp::ModelMechanicsTool;
use sylvia_app::authority::{content_reads, guided, player_reads, snapshots};
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::authority::{
    CampaignConstructionBasis, CampaignDisplaySnapshot, CampaignHead, CampaignIndexEntry, CampaignSnapshot,
    CanonicalEvent, CanonicalReplay, ModelDecisionBoundary,
};
use sylvia_domain::session::{SessionContext, SessionMessage, SessionRecord};
use sylvia_provider::BoxFuture;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle, StoreResult};

fn coded(error: StoreError) -> CodedError {
    crate::commands::params::store_error(error)
}

/// The owner's reads over one store handle (and the narration and audit state it carries).
#[derive(Debug, Clone)]
pub struct OwnerReads {
    store: StoreHandle,
    pub(crate) reads: sylvia_app::authority::campaign_reads::CampaignReads,
    /// This owner's own identity, which `execute_action` checks a command's owner against.
    owner_id: String,
}

impl OwnerReads {
    /// The reads of the owner `owner_id`, which may also execute its mechanics.
    pub fn for_owner(store: StoreHandle, owner_id: impl Into<String>) -> Self {
        Self {
            reads: sylvia_app::authority::campaign_reads::CampaignReads::new(store.clone()),
            store,
            owner_id: owner_id.into(),
        }
    }

    /// This owner's own identity.
    pub(crate) fn owner_id(&self) -> &str {
        &self.owner_id
    }

    /// The store handle the reads go to (for the GM turn's `TurnOwner` delegation).
    pub(crate) fn store(&self) -> &StoreHandle {
        &self.store
    }

    /// One read on the store thread, refused once the owner is closing. Two reads in one `work` see
    /// the same saved campaign.
    fn read<'a, T: Send + 'static>(
        &'a self,
        work: impl FnOnce(&AuthorityStore) -> StoreResult<T> + Send + 'static,
    ) -> BoxFuture<'a, CodedResult<T>> {
        Box::pin(async move {
            let _operation = self.store.operation().map_err(coded)?;
            self.store.call(move |store| work(store)).await.map_err(coded)
        })
    }

    /// The campaign rail's entries, refused once the owner is closing.
    pub async fn campaign_index(&self) -> CodedResult<Vec<CampaignIndexEntry>> {
        // `with self._operation():`, refused once the owner is closing.
        let _operation = self.store.operation().map_err(coded)?;
        self.store.call(|store| store.campaign_index_entries()).await.map_err(coded)
    }

    /// Whether the admin full audit is on.
    pub fn admin_full_audit_enabled(&self) -> CodedResult<bool> {
        let _operation = self.store.operation().map_err(coded)?;
        Ok(self.store.narration().admin_full_audit_enabled())
    }

    /// Adds one record to the admin full audit's in-memory trace.
    pub fn record_admin_full_audit(&self, payload: Json) -> CodedResult<()> {
        let _operation = self.store.operation().map_err(coded)?;
        self.store.narration().record_admin_full_audit(payload).map_err(coded)
    }

    /// The campaign knowledge catalog a Plan's opening request carries.
    pub async fn campaign_knowledge_catalog_for_plan(
        &self,
        campaign_id: &str,
        plan: &JsonMap,
    ) -> CodedResult<JsonMap> {
        content_reads::campaign_knowledge_catalog_for_plan(&self.store, campaign_id, plan)
            .await
            .map_err(coded)
    }

    /// The campaign's mechanics catalog as the preflight reads it: the fields it reads carry over
    /// and the rest keep their defaults (`category` is `"mechanic"`, no parameter derivations).
    pub async fn catalog(&self, campaign_id: &str) -> CodedResult<Vec<ModelMechanicsTool>> {
        let tools = content_reads::catalog(&self.store, campaign_id, false).await.map_err(coded)?;
        Ok(tools.into_iter().map(model_tool).collect())
    }
}

/// A catalog tool as a model mechanics tool: the fields the provider projection reads carry
/// over; the rest keep `ModelMechanicsTool`'s defaults.
pub fn model_tool(tool: content_reads::CatalogTool) -> ModelMechanicsTool {
    let mut projected = ModelMechanicsTool::new(
        tool.package_id,
        tool.package_version,
        tool.package_sha256,
        tool.name,
        tool.capability,
        tool.input_schema,
    );
    projected.description = tool.description;
    projected.model_behavior = tool.model_behavior;
    projected
}

impl OpeningReads for OwnerReads {
    fn session_context<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<SessionContext>> {
        Box::pin(async move { self.store.session_context(session_id).await.map_err(coded) })
    }

    fn session_record<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<SessionRecord>> {
        Box::pin(async move {
            let _operation = self.store.operation().map_err(coded)?;
            self.store.session_record(session_id).await.map_err(coded)
        })
    }

    fn session_context_since<'a>(
        &'a self,
        earlier: SessionContext,
    ) -> BoxFuture<'a, CodedResult<SessionContext>> {
        Box::pin(async move { self.store.session_context_since(earlier).await.map_err(coded) })
    }

    fn last_message_sequence<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<Option<i64>>> {
        Box::pin(async move { self.store.last_message_sequence(session_id).await.map(Some).map_err(coded) })
    }

    fn session_evidence<'a>(
        &'a self,
        session_id: &'a str,
        content_kinds: &'a [&'a str],
    ) -> BoxFuture<'a, CodedResult<Vec<SessionMessage>>> {
        Box::pin(async move {
            self.store.session_evidence_of_kinds(session_id, content_kinds).await.map_err(coded)
        })
    }

    fn model_context_owner<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<JsonMap>>> {
        Box::pin(
            async move { content_reads::model_context_owner(&self.store, campaign_id).await.map_err(coded) },
        )
    }

    fn player_action_context<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>> {
        Box::pin(
            async move { player_reads::player_action_context(&self.store, campaign_id).await.map_err(coded) },
        )
    }

    fn player_action_response_context<'a>(
        &'a self,
        campaign_id: &'a str,
        response: &'a JsonMap,
    ) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>> {
        Box::pin(async move {
            player_reads::player_action_response_context(&self.store, campaign_id, response)
                .await
                .map_err(coded)
        })
    }

    fn action_sequence_response_results<'a>(
        &'a self,
        session_id: &'a str,
        basis_message_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>> {
        Box::pin(async move {
            player_reads::action_sequence_response_results(&self.store, session_id, Some(basis_message_id))
                .await
                .map_err(coded)
        })
    }

    fn canonical_replay<'a>(
        &'a self,
        campaign_id: &'a str,
        acknowledged_sequence: i64,
    ) -> BoxFuture<'a, CodedResult<CanonicalReplay>> {
        Box::pin(async move {
            player_reads::canonical_replay(
                &self.store,
                self.store.narration(),
                campaign_id,
                acknowledged_sequence,
            )
            .await
            .map_err(coded)
        })
    }

    fn ruleset_gm_operating_guide<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<String>>> {
        Box::pin(async move {
            content_reads::ruleset_gm_operating_guide(&self.store, campaign_id).await.map_err(coded)
        })
    }

    fn model_context_snapshot<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<(CampaignDisplaySnapshot, Option<ModelDecisionBoundary>)>> {
        Box::pin(async move { self.reads.model_context_snapshot(campaign_id).await.map_err(coded) })
    }

    fn campaign_knowledge_catalog<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>> {
        Box::pin(async move {
            content_reads::campaign_knowledge_catalog(&self.store, session_id).await.map_err(coded)
        })
    }

    fn package_text_file<'a>(
        &'a self,
        package_id: &'a str,
        version: &'a str,
        sha256: &'a str,
        path: &'a str,
        maximum_bytes: i64,
    ) -> BoxFuture<'a, CodedResult<String>> {
        Box::pin(async move {
            self.store
                .package_text_file(package_id, version, sha256, path, maximum_bytes)
                .await
                .map_err(coded)
        })
    }

    fn snapshot<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<CampaignSnapshot>> {
        Box::pin(async move { snapshots::snapshot(&self.store, campaign_id).await.map_err(coded) })
    }

    fn campaign_head<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<CampaignHead>> {
        Box::pin(async move { self.reads.campaign_head(campaign_id).await.map_err(coded) })
    }

    fn campaign_action_events<'a>(
        &'a self,
        campaign_id: &'a str,
        action_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<(CampaignHead, Vec<CanonicalEvent>)>> {
        Box::pin(async move {
            snapshots::campaign_action_events(&self.store, campaign_id, action_id).await.map_err(coded)
        })
    }

    fn campaign_talk<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Vec<CanonicalEvent>>> {
        let campaign = campaign_id.to_owned();
        self.read(move |store| store.campaign_talk(&campaign))
    }

    fn campaign_head_and_talk<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<(CampaignHead, Vec<CanonicalEvent>)>> {
        let campaign = campaign_id.to_owned();
        self.read(move |store| Ok((store.campaign_head(&campaign)?, store.campaign_talk(&campaign)?)))
    }

    fn events_of_actions<'a>(
        &'a self,
        campaign_id: &'a str,
        action_ids: &'a [&'a str],
    ) -> BoxFuture<'a, CodedResult<Vec<CanonicalEvent>>> {
        let campaign = campaign_id.to_owned();
        let ids: Vec<String> = action_ids.iter().map(|id| (*id).to_owned()).collect();
        self.read(move |store| {
            store.events_of_actions(&campaign, &ids.iter().map(String::as_str).collect::<Vec<_>>())
        })
    }

    fn results_committed_after<'a>(
        &'a self,
        campaign_id: &'a str,
        sequence: i64,
    ) -> BoxFuture<'a, CodedResult<Vec<CanonicalEvent>>> {
        let campaign = campaign_id.to_owned();
        self.read(move |store| store.results_committed_after(&campaign, sequence))
    }

    fn committed_action_ids<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Vec<String>>> {
        let campaign = campaign_id.to_owned();
        self.read(move |store| store.committed_action_ids(&campaign))
    }

    fn campaign_construction_basis<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<CampaignConstructionBasis>> {
        Box::pin(
            async move { guided::campaign_construction_basis(&self.store, campaign_id).await.map_err(coded) },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    /// A real catalog tool (Riichi's, from the participant profile) projected for the model: the
    /// fields the provider projection reads carry over, and the rest keep their defaults.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_catalog_tool_projects_its_model_fields_and_keeps_the_defaults() {
        let folder = std::env::temp_dir().join(format!("sylvia-owner-tool-{}", std::process::id()));
        if let Err(error) = std::fs::remove_dir_all(&folder) {
            assert_eq!(
                error.kind(),
                std::io::ErrorKind::NotFound,
                "cannot clear the old work folder {}: {error}",
                folder.display()
            );
        }
        std::fs::create_dir_all(&folder).unwrap();
        let database = folder.join("authority.sqlite3");
        let source = crate::util::source_root()
            .join("crates/sylvia-store/tests/vectors/stored_authority/cast.sqlite3.gz");
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(std::fs::File::open(source).unwrap()).read_to_end(&mut bytes).unwrap();
        std::fs::write(&database, bytes).unwrap();
        let path = database.clone();
        let (store, thread) =
            StoreHandle::spawn(move || sylvia_store::AuthorityStore::open_for_application_owner(&path, None))
                .unwrap();
        let tools =
            sylvia_app::authority::content_reads::catalog(&store, "campaign-table", false).await.unwrap();
        let tool = tools.into_iter().next().expect("Riichi's DM campaign admits its tools");
        let projected = model_tool(tool.clone());
        let mut want = ModelMechanicsTool::new(
            tool.package_id.clone(),
            tool.package_version.clone(),
            tool.package_sha256.clone(),
            tool.name.clone(),
            tool.capability.clone(),
            tool.input_schema.clone(),
        );
        want.description = tool.description.clone();
        want.model_behavior = tool.model_behavior;
        assert_eq!(projected, want);
        assert_eq!(projected.category, "mechanic");
        assert_eq!(projected.parameter_derivations, None);
        drop(store);
        tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
        let _ = std::fs::remove_dir_all(folder);
    }
}
