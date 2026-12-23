//! Character portraits, ready-made and imported: who in a campaign has one, and one image by its art id.
//!
//! `campaign_portraits` is a display read: one store call for the cast, then the match runs on a
//! blocking thread from the cached catalogue. `portrait_image` runs as its own task and reads its
//! one file on a blocking thread; it never reaches the store thread.

use crate::params::{params, store_error};
use crate::CommandHost;
use serde_json::json;
use std::sync::Arc;
use sylvia_base::{CodedError, CodedResult, Json};

fn joined(error: tokio::task::JoinError) -> CodedError {
    CodedError::new("internal_error", error.to_string())
}

params! { pub struct CampaignPortraits { campaign_id: String } }

/// Who in the campaign has a portrait, by art id and frame (`CastPortraits::to_reply`).
pub async fn handle_campaign_portraits(ctx: &CommandHost, p: CampaignPortraits) -> CodedResult<Json> {
    let cast = sylvia_app::portraits::campaign_cast(&ctx.store, &p.campaign_id).await.map_err(store_error)?;
    let bundled = Arc::clone(&ctx.bundled);
    let storage_root = Arc::clone(&ctx.storage_root);
    let answer = tokio::task::spawn_blocking(move || {
        sylvia_app::portraits::portraits_for(&bundled, &storage_root, cast)
    })
    .await
    .map_err(joined)?;
    Ok(answer.to_reply(&p.campaign_id))
}

params! { pub struct PortraitImage { art_id: String } }

/// `{art_id, image}`: the image as a `data:` URL (WebP, or PNG or JPEG for an imported one), or
/// `null` for an unknown art id or a missing, altered or unreadable file (the page then keeps the
/// initials).
pub async fn handle_portrait_image(ctx: &CommandHost, p: PortraitImage) -> CodedResult<Json> {
    let bundled = Arc::clone(&ctx.bundled);
    let art_id = p.art_id.clone();
    let storage_root = Arc::clone(&ctx.storage_root);
    let image = tokio::task::spawn_blocking(move || {
        sylvia_app::portraits::portrait_image(&bundled, &storage_root, &art_id)
    })
    .await
    .map_err(joined)?;
    Ok(json!({"art_id": p.art_id, "image": image}))
}
