//! The commands behind "Bring your world into Sylvia": many files reviewed, then saved one by one.

use crate::commands::params::{params, refused, store_error, Text};
use crate::dispatch_types::DispatchContext;
use crate::webui::MAX_UPLOAD_BYTES;
use std::path::PathBuf;
use std::sync::Arc;
use sylvia_app::character_card_import::Decided;
use sylvia_app::import_repair_sessions::{domain_caught_as, CaughtAs};
use sylvia_app::import_review::ImportReviews;
use sylvia_base::{CodedError, CodedResult, Json};
use sylvia_domain::DomainResult;

/// A review's step off the owner's own thread. What the player can act on is
/// `import_review_invalid` with its own text.
async fn step(
    ctx: &DispatchContext,
    work: impl FnOnce(&ImportReviews, &std::path::Path) -> DomainResult<Json> + Send + 'static,
) -> CodedResult<Json> {
    let (reviews, storage_root) = (Arc::clone(&ctx.import_reviews), ctx.storage_root.clone());
    let outcome = tokio::task::spawn_blocking(move || work(&reviews, &storage_root))
        .await
        .map_err(|error| CodedError::new("internal_error", error.to_string()))?;
    outcome.map_err(|error| match domain_caught_as(&error) {
        CaughtAs::Value | CaughtAs::Os => refused("import_review_invalid", error.message().to_owned()),
        _ => store_error(sylvia_store::StoreError::from(error)),
    })
}

/// A disk that won't say how full it is fails at the write instead.
fn free_bytes(storage_root: &std::path::Path) -> u64 {
    crate::desktop_update::storage::disk_free(storage_root).unwrap_or(u64::MAX)
}

params! {
    /// `read_now` reads every file before the answer, for files that are gone after it.
    pub(crate) struct OpenImportReview { source_paths: Vec<String>, folder: bool, read_now: bool }
}

/// The files or folders the player chose, listed for a review.
pub(crate) async fn handle_open_import_review(
    ctx: &DispatchContext,
    p: OpenImportReview,
) -> CodedResult<Json> {
    step(ctx, move |reviews, storage_root| {
        let paths: Vec<PathBuf> = p.source_paths.iter().map(PathBuf::from).collect();
        let mut reply = reviews.open(storage_root, &paths, p.folder, free_bytes(storage_root))?;
        while p.read_now && reply["status"] == "reading" {
            let id = reply["review_id"].as_str().unwrap_or_default().to_owned();
            let mut next = reviews.read_on(storage_root, &id)?;
            for list in ["items", "unread"] {
                let mut so_far = reply[list].take();
                if let (Some(so_far), Some(more)) = (so_far.as_array_mut(), next[list].as_array_mut()) {
                    so_far.append(more);
                }
                next[list] = so_far;
            }
            reply = next;
        }
        Ok(reply)
    })
    .await
}

/// What a browser sends of a folder in one request, with room for the form around it.
const MOST_SENT: u64 = MAX_UPLOAD_BYTES as u64 - 1024 * 1024;

params! {
    /// The names in a folder the player chose in a browser, and the size of each file.
    pub(crate) struct ListImportFolder { names: Vec<String>, sizes: Vec<i64> }
}

/// The folder listed for a review, with the files the browser has to send.
pub(crate) async fn handle_list_import_folder(
    ctx: &DispatchContext,
    p: ListImportFolder,
) -> CodedResult<Json> {
    if p.names.len() != p.sizes.len() {
        return Err(refused("import_review_invalid", "Choose the folder again.".to_owned()));
    }
    step(ctx, move |reviews, storage_root| {
        let sizes = p.sizes.iter().map(|size| size.unsigned_abs());
        let names: Vec<(String, u64)> = p.names.into_iter().zip(sizes).collect();
        reviews.list_folder(storage_root, &names, MOST_SENT, free_bytes(storage_root))
    })
    .await
}

params! {
    /// `files` are the places of the sent files in the folder's list, in the order of `source_paths`.
    pub(crate) struct AddImportReviewFiles { review_id: String, source_paths: Vec<String>, files: Vec<i64> }
}

/// Files a browser sent for the review, read before the answer.
pub(crate) async fn handle_add_import_review_files(
    ctx: &DispatchContext,
    p: AddImportReviewFiles,
) -> CodedResult<Json> {
    if p.source_paths.len() != p.files.len() {
        return Err(refused("import_review_invalid", "Choose the folder again.".to_owned()));
    }
    step(ctx, move |reviews, storage_root| {
        let places = p.files.iter().map(|place| usize::try_from(*place).unwrap_or(usize::MAX));
        let sent = places.zip(p.source_paths.iter().map(PathBuf::from)).collect();
        reviews.receive(storage_root, &p.review_id, sent, free_bytes(storage_root))
    })
    .await
}

params! {
    pub(crate) struct ReadImportReview { review_id: String }
}

/// The next few files of the review.
pub(crate) async fn handle_read_import_review(
    ctx: &DispatchContext,
    p: ReadImportReview,
) -> CodedResult<Json> {
    step(ctx, move |reviews, storage_root| reviews.read_on(storage_root, &p.review_id)).await
}

params! {
    pub(crate) struct SaveImportReviewItem {
        review_id: String, source_sha256: String, item: Option<i64>, name: Option<String>,
        character_note: Option<Text>, lorebook: bool,
        without_picture: Option<bool>,
    }
}

/// One item of the review saved as the player left it.
pub(crate) async fn handle_save_import_review_item(
    ctx: &DispatchContext,
    p: SaveImportReviewItem,
) -> CodedResult<Json> {
    step(ctx, move |reviews, storage_root| {
        let decided = Decided {
            // One the file doesn't have is refused like any other.
            item: p.item.map(|item| usize::try_from(item).unwrap_or(usize::MAX)),
            name: p.name.as_deref(),
            note: p.character_note.as_ref().map(|note| note.0.as_str()),
            without_picture: p.without_picture.unwrap_or(false),
        };
        reviews.save(storage_root, &p.review_id, &p.source_sha256, p.lorebook, decided)
    })
    .await
}

params! {
    pub(crate) struct CloseImportReview { review_id: String }
}

/// The review closed and its copies removed.
pub(crate) async fn handle_close_import_review(
    ctx: &DispatchContext,
    p: CloseImportReview,
) -> CodedResult<Json> {
    step(ctx, move |reviews, _| {
        reviews.close(&p.review_id);
        Ok(serde_json::json!({"status": "closed"}))
    })
    .await
}
