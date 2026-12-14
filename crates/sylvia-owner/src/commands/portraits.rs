//! The ready-made character portraits: who in a campaign has one, and one image by its art id.
//!
//! `campaign_portraits` is a display read: one store call for the cast, then the match runs on a
//! blocking thread from the cached catalogue. `portrait_image` runs as its own task and reads its
//! one file on a blocking thread; it never reaches the store thread.

use crate::commands::params::{params, store_error};
use crate::dispatch_types::DispatchContext;
use std::sync::Arc;
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};

fn joined(error: tokio::task::JoinError) -> CodedError {
    CodedError::new("internal_error", error.to_string())
}

params! { pub(crate) struct CampaignPortraits { campaign_id: String } }

/// `{campaign_id, actors: {id: art id}, speakers: {name: art id}, art: {art id: {frame}}}`.
pub(crate) async fn handle_campaign_portraits(
    ctx: &DispatchContext,
    p: CampaignPortraits,
) -> CodedResult<Json> {
    let cast = sylvia_app::portraits::campaign_cast(&ctx.store, &p.campaign_id).await.map_err(store_error)?;
    let bundled = Arc::clone(&ctx.bundled);
    let answer = tokio::task::spawn_blocking(move || {
        sylvia_app::portraits::portraits_for(&bundled, &p.campaign_id, cast)
    })
    .await
    .map_err(joined)?;
    Ok(Json::Object(answer))
}

params! { pub(crate) struct PortraitImage { art_id: String } }

/// `{art_id, image}`: the image as a `data:image/webp` URL, or `null` for an unknown art id or a
/// missing, altered or unreadable file (the page then keeps the initials).
pub(crate) async fn handle_portrait_image(ctx: &DispatchContext, p: PortraitImage) -> CodedResult<Json> {
    let bundled = Arc::clone(&ctx.bundled);
    let art_id = p.art_id.clone();
    let image = tokio::task::spawn_blocking(move || sylvia_app::portraits::portrait_image(&bundled, &art_id))
        .await
        .map_err(joined)?;
    let mut answer = JsonMap::new();
    answer.insert("art_id".into(), Json::from(p.art_id));
    answer.insert("image".into(), image.map_or(Json::Null, Json::from));
    Ok(Json::Object(answer))
}
