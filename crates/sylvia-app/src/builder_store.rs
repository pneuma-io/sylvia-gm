//! The application owner as the Builder's synchronous tools see it: the owner methods the Builder
//! calls, each one job on the store thread (`StoreHandle::call_blocking`).
//!
//! The Builder's tools call the owner from inside the turn, which holds the owner's operation, and
//! each method runs once on the store thread, so the generic `sylvia-app` code
//! (`BuilderSourceSelection`, the materializers, `campaign_plan_sources`) runs unchanged over a
//! [`BlockingStore`]. Call it only off the async runtime: from a Builder tool (which runs under
//! `spawn_blocking`) or inside `spawn_blocking`.

use crate::builder_references::ReferenceOwner;
use crate::campaign_library_selection::SelectionOwner;
use crate::library_sources::LibraryOwner;
use crate::plan_snapshot::PlanSnapshotOwner;
use sylvia_base::JsonMap;
use sylvia_domain::package_library::{PackageCandidate, ParticipantArtifactDeclaration};
use sylvia_store::tool_cache::ToolCache;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle, StoreResult};

/// One owned handle to the store, for synchronous Builder callbacks.
#[derive(Debug, Clone)]
pub struct BlockingStore {
    pub store: StoreHandle,
}

impl BlockingStore {
    pub fn new(store: StoreHandle) -> Self {
        Self { store }
    }

    /// Run `operation` on the store thread and wait for it.
    pub fn run<R, F>(&self, operation: F) -> StoreResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&mut AuthorityStore) -> StoreResult<R> + Send + 'static,
    {
        self.store.call_blocking(operation)
    }
}

impl LibraryOwner for BlockingStore {
    type Error = StoreError;

    fn kept_packages(&self) -> Option<&ToolCache> {
        Some(self.store.tool_cache())
    }

    fn package_candidates(&self) -> StoreResult<Vec<PackageCandidate>> {
        self.run(|store| AuthorityStore::package_candidates(store))
    }

    fn package_candidate(&self, candidate_id: &str) -> StoreResult<PackageCandidate> {
        let candidate_id = candidate_id.to_owned();
        self.run(move |store| AuthorityStore::package_candidate(store, &candidate_id))
    }

    fn package_file_paths(
        &self,
        package_id: &str,
        version: &str,
        sha256: &str,
        maximum_files: i64,
    ) -> StoreResult<Vec<String>> {
        let (package_id, version, sha256) = (package_id.to_owned(), version.to_owned(), sha256.to_owned());
        self.run(move |store| {
            AuthorityStore::package_file_paths(store, &package_id, &version, &sha256, maximum_files)
        })
    }

    fn package_text_file(
        &self,
        package_id: &str,
        version: &str,
        sha256: &str,
        path: &str,
        maximum_bytes: i64,
    ) -> StoreResult<String> {
        let (package_id, version, sha256, path) =
            (package_id.to_owned(), version.to_owned(), sha256.to_owned(), path.to_owned());
        self.run(move |store| {
            AuthorityStore::package_text_file(store, &package_id, &version, &sha256, &path, maximum_bytes)
        })
    }

    fn package_record(&self, package_id: &str, version: &str, sha256: &str) -> StoreResult<JsonMap> {
        let (package_id, version, sha256) = (package_id.to_owned(), version.to_owned(), sha256.to_owned());
        self.run(move |store| AuthorityStore::package_record(store, &package_id, &version, &sha256))
    }

    fn package_label(&self, package_id: &str, version: &str, sha256: &str) -> StoreResult<String> {
        let (package_id, version, sha256) = (package_id.to_owned(), version.to_owned(), sha256.to_owned());
        self.run(move |store| AuthorityStore::package_label(store, &package_id, &version, &sha256))
    }
}

impl ReferenceOwner for BlockingStore {
    fn install_package_archive(&self, archive: &[u8], install_id: &str) -> StoreResult<PackageCandidate> {
        let (archive, install_id) = (archive.to_vec(), install_id.to_owned());
        self.run(move |store| crate::package_library::install_package_archive(&*store, &archive, &install_id))
    }
}

impl SelectionOwner for BlockingStore {
    fn exact_participant_declarations(
        &self,
        package_id: &str,
        version: &str,
        sha256: &str,
    ) -> StoreResult<Vec<ParticipantArtifactDeclaration>> {
        let (package_id, version, sha256) = (package_id.to_owned(), version.to_owned(), sha256.to_owned());
        self.run(move |store| {
            <AuthorityStore as SelectionOwner>::exact_participant_declarations(
                store,
                &package_id,
                &version,
                &sha256,
            )
        })
    }

    fn export_package_candidate(&self, candidate_id: &str) -> StoreResult<Vec<u8>> {
        let candidate_id = candidate_id.to_owned();
        self.run(move |store| {
            <AuthorityStore as SelectionOwner>::export_package_candidate(store, &candidate_id)
        })
    }

    fn holds_published_package(&self, identity: (&str, &str, &str)) -> StoreResult<bool> {
        let (package_id, version, sha256) =
            (identity.0.to_owned(), identity.1.to_owned(), identity.2.to_owned());
        self.run(move |store| {
            AuthorityStore::holds_published_package(store, (&package_id, &version, &sha256))
        })
    }
}

impl PlanSnapshotOwner for BlockingStore {
    type Error = StoreError;

    fn package_candidates(&self) -> StoreResult<Vec<PackageCandidate>> {
        LibraryOwner::package_candidates(self)
    }

    fn export_package_candidate(&self, candidate_id: &str) -> StoreResult<Vec<u8>> {
        SelectionOwner::export_package_candidate(self, candidate_id)
    }
}

/// The value error classes a store rejection can carry back from the domain code.
const VALUE_ERRORS: [&str; 7] = [
    "ValueError",
    "JSONDecodeError",
    "UnicodeDecodeError",
    "ContentShapeError",
    "CampaignPlanFieldsError",
    "CampaignPlanReferenceError",
    "StaleWorkspaceFileError",
];

/// A diagnostic read back from its owner payload.
fn diagnostic(payload: &sylvia_base::Json) -> sylvia_domain::error::RulesetDiagnostic {
    let text = |key: &str| payload.get(key).and_then(sylvia_base::Json::as_str).map(str::to_owned);
    sylvia_domain::error::RulesetDiagnostic {
        code: text("code").unwrap_or_default(),
        phase: text("phase").unwrap_or_default(),
        message: text("message").unwrap_or_default(),
        file: text("file"),
        path: text("path"),
        line: payload
            .get("line")
            .and_then(sylvia_base::Json::as_u64)
            .and_then(|line| usize::try_from(line).ok()),
        package_id: text("package_id"),
        item_id: text("item_id"),
        expected: text("expected"),
        actual: text("actual"),
        guidance: text("guidance"),
    }
}

/// A store failure as the Builder's domain callbacks raise it: the same class, code, message and
/// diagnostics; a fault the owner does not catch stays uncaught.
pub fn domain_error(error: StoreError) -> sylvia_domain::DomainError {
    use sylvia_domain::DomainError;
    let Some(coded) = error.rejection() else {
        return DomainError::uncaught("RuntimeError", error.to_string());
    };
    let class = coded.error_type.unwrap_or("CommandRejected");
    let diagnostics = coded.diagnostics.iter().map(diagnostic).collect();
    if VALUE_ERRORS.contains(&class) {
        DomainError::Diagnosed { error_type: class, message: coded.message, diagnostics }
    } else {
        DomainError::Rejected {
            error_type: class,
            code: coded.code,
            message: coded.message,
            diagnostics,
            mechanics: None,
        }
    }
}
