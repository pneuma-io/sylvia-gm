//! The page's reads that the desktop app answers with its model's and session loop's state as well:
//! here there is only the record, and whether a response is running.

use crate::host::Response;
use serde_json::json;
use sylvia_app::authority::campaign_reads::CampaignReads;
use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_commands::owner_json::session_record_value;
use sylvia_commands::session_reads::{history_page, shown_messages, SessionHistoryPage};
use sylvia_commands::CommandHost;

/// One page of the story's saved history.
pub(crate) async fn history(
    host: &CommandHost,
    reads: &CampaignReads,
    page: SessionHistoryPage,
) -> CodedResult<Json> {
    let page = history_page(host, reads, &page.session_id, page.before_sequence.0, page.limit.0).await?;
    let mut reply = JsonMap::new();
    reply.insert("session".into(), session_record_value(&page.session));
    reply.insert("messages".into(), shown_messages(&page.messages)?);
    reply.insert("thinking".into(), json!([]));
    reply.extend(page.fields);
    for (key, value) in [
        ("provisional", json!([])),
        ("activity", Json::Null),
        ("activity_progress", Json::Null),
        ("context_status_hint", Json::Null),
        ("reasoning_state", Json::Null),
        ("speed_state", Json::Null),
        ("model_state", Json::Null),
    ] {
        reply.insert(key.into(), value);
    }
    Ok(Json::Object(reply))
}

/// What the page checks before reading again while a response runs.
pub(crate) fn display_changes(
    host: &CommandHost,
    response: Option<&Response>,
    campaign_id: &str,
) -> CodedResult<Json> {
    let work = &host.store.lanes().work;
    // Before the counters, as the owner reads it.
    let busy = work.count(campaign_id) != 0 || work.ensure_not_transitioning(campaign_id).is_err();
    let changes = sylvia_store::display_changes::display_changes();
    Ok(json!({
        "epoch": changes.epoch,
        "messages": changes.messages,
        "campaign": changes.campaign,
        "gated": changes.gated,
        "held": host.store.narration().presentation(campaign_id).is_some(),
        "busy": busy,
        "live": {
            "run": response.map_or(json!("idle"), |response| json!({"active": response.attempt_id()})),
            "activity_progress": null,
            "context_status_hint": null,
            "provisional": [],
        },
    }))
}
