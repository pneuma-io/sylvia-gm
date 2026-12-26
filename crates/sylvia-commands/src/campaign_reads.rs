//! The campaign rail and what a player reads of a campaign: its snapshots and the player
//! projection, whole or by page.

use crate::params::{params, store_error};
use crate::CommandHost;
use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_store::authority::{CampaignIndexEntry, DAMAGED_AVAILABILITY};
use sylvia_store::set_aside::DamagedPackage;
use sylvia_store::AuthorityStore;

params! {
    pub struct CampaignId { campaign_id: String }
}

/// The whole campaign's player projection.
pub async fn handle_player_projection(ctx: &CommandHost, p: CampaignId) -> CodedResult<Json> {
    let projections = sylvia_app::authority::player_projection::player_projection(&ctx.store, &p.campaign_id)
        .await
        .map_err(sylvia_app::authority::actions::ActionError::into_coded)?;
    crate::owner_json::json_value(&Json::Array(
        projections.iter().map(crate::owner_json::player_projection_value).collect(),
    ))
}

/// The desktop's snapshot of a campaign, complete or display-only.
pub async fn handle_snapshot(ctx: &CommandHost, p: CampaignId, display_only: bool) -> CodedResult<Json> {
    use sylvia_app::authority::snapshots::{desktop_snapshot, DesktopSnapshot};
    match desktop_snapshot(&ctx.store, &p.campaign_id, display_only).await.map_err(store_error)? {
        DesktopSnapshot::Full(snapshot) => crate::owner_json::snapshot_value(&snapshot),
        DesktopSnapshot::Display(snapshot) => crate::owner_json::display_snapshot_value(&snapshot),
    }
}

params! {
    pub struct PlayerProjectionPage { campaign_id: String, after_sequence: Option<i64> }
}

/// The player projections after a sequence, each with its fields in order.
pub async fn handle_player_projection_page(ctx: &CommandHost, p: PlayerProjectionPage) -> CodedResult<Json> {
    let after_sequence = p.after_sequence.map(Json::from);
    let projections = sylvia_app::authority::player_projection::player_projection_page(
        &ctx.store,
        &p.campaign_id,
        after_sequence.as_ref(),
    )
    .await
    .map_err(sylvia_app::authority::actions::ActionError::into_coded)?;
    let items = projections.iter().map(crate::owner_json::player_projection_value).collect();
    crate::owner_json::json_value(&Json::Array(items))
}

params! {
    pub struct PlayerProjectionUpdate {
        campaign_id: String, after_sequence: Option<i64>, key: Option<String>, kept_cards: Json,
    }
}

/// A page's projection after a sequence: its items, the newest event they cover, the key
/// to give back and the kept cards' buttons, or `{"stale": true}` when the page reads its window
/// again.
pub async fn handle_player_projection_update(
    ctx: &CommandHost,
    p: PlayerProjectionUpdate,
) -> CodedResult<Json> {
    use sylvia_app::authority::player_projection::{player_projection_update, ProjectionUpdate};
    let after_sequence = p.after_sequence.map(Json::from);
    let kept_cards = match p.kept_cards {
        Json::Null => Json::Array(Vec::new()),
        cards => cards,
    };
    let update = player_projection_update(
        &ctx.store,
        &p.campaign_id,
        after_sequence.as_ref(),
        p.key.as_deref(),
        &kept_cards,
    )
    .await
    .map_err(sylvia_app::authority::actions::ActionError::into_coded)?;
    let reply = match update {
        ProjectionUpdate::Stale => serde_json::json!({ "stale": true }),
        ProjectionUpdate::Page { items, through, key, cards } => {
            let cards: Vec<Json> = cards
                .into_iter()
                .map(|(action_id, controls)| {
                    let available: Vec<bool> = controls.iter().map(|(available, _)| *available).collect();
                    let reasons: Vec<Json> = controls.into_iter().map(|(_, reason)| reason).collect();
                    serde_json::json!({
                        "action_id": action_id,
                        "result_card_action_availability": available,
                        "result_card_action_reasons": reasons,
                    })
                })
                .collect();
            let items: Vec<Json> = items.iter().map(crate::owner_json::player_projection_value).collect();
            serde_json::json!({ "items": items, "through": through, "key": key, "cards": cards })
        }
    };
    crate::owner_json::json_value(&reply)
}

/// A model guidance decision's reply: its fields in declaration order.
pub fn model_guidance_value(decision: &sylvia_domain::model_capability::ModelGuidanceDecision) -> Json {
    let fields = decision.fields();
    let mut value = JsonMap::new();
    value.insert("registry_version".into(), fields.registry_version.clone().into());
    value.insert("model_id".into(), fields.model_id.clone().into());
    value.insert("minimum_tier_id".into(), fields.minimum_tier_id.clone().into());
    value.insert("placement_tier_id".into(), fields.placement_tier_id.clone().into());
    value.insert("placement_evidence_sha256".into(), fields.placement_evidence_sha256.clone().into());
    value.insert("status".into(), fields.status.as_str().into());
    value.insert("warning_code".into(), fields.warning_code.clone().into());
    value.insert("override_accepted".into(), fields.override_accepted.into());
    Json::Object(value)
}

fn session_entry_value(entry: &sylvia_store::authority::CampaignSessionIndexEntry) -> Json {
    let mut value = JsonMap::new();
    value.insert("session_id".into(), entry.session_id.clone().into());
    value.insert("role".into(), entry.role.clone().into());
    value.insert("status".into(), entry.status.clone().into());
    value.insert("provider_id".into(), entry.provider_id.clone().into());
    value.insert("model_id".into(), entry.model_id.clone().into());
    value.insert("selected_skill".into(), entry.selected_skill.clone().into());
    value.insert(
        "model_guidance".into(),
        entry.model_guidance.as_ref().map_or(Json::Null, model_guidance_value),
    );
    Json::Object(value)
}

/// A campaign rail entry: its fields in declaration order.
pub fn campaign_entry_value(entry: &CampaignIndexEntry) -> Json {
    let mut value = JsonMap::new();
    value.insert("campaign_id".into(), entry.campaign_id.clone().into());
    value.insert("display_name".into(), entry.display_name.clone().into());
    value.insert("lifecycle".into(), entry.lifecycle.clone().into());
    value.insert("writer".into(), entry.writer.clone().into());
    value.insert("revision".into(), entry.revision.into());
    value.insert("ruleset_summary".into(), entry.ruleset_summary.clone().into());
    value.insert("package_summary".into(), entry.package_summary.clone().into());
    value.insert("package_count".into(), entry.package_count.into());
    value.insert("playable".into(), entry.playable.into());
    value.insert("availability".into(), entry.availability.clone().into());
    value.insert("ruleset_id".into(), entry.ruleset_id.clone().into());
    value.insert("ruleset_label".into(), entry.ruleset_label.clone().into());
    value.insert("campaign_setting_id".into(), entry.campaign_setting_id.clone().into());
    value.insert("campaign_setting_label".into(), entry.campaign_setting_label.clone().into());
    value.insert("session_activity_ordinal".into(), entry.session_activity_ordinal.into());
    value.insert("turn_id".into(), entry.turn_id.clone().into());
    value.insert("turn_status".into(), entry.turn_status.clone().into());
    value.insert("session_id".into(), entry.session_id.clone().into());
    value.insert("session_status".into(), entry.session_status.clone().into());
    value.insert("provider_id".into(), entry.provider_id.clone().into());
    value.insert("model_id".into(), entry.model_id.clone().into());
    value.insert("sessions".into(), Json::Array(entry.sessions.iter().map(session_entry_value).collect()));
    Json::Object(value)
}

/// The campaign rail.
pub async fn handle_campaign_index(ctx: &CommandHost) -> CodedResult<Json> {
    let _operation = ctx.operation()?;
    let read = |store: &mut AuthorityStore| {
        let entries = store.campaign_index_entries()?;
        let set_aside = store.set_aside();
        let unread = |entry: &CampaignIndexEntry| {
            entry.availability == DAMAGED_AVAILABILITY && set_aside.campaign(&entry.campaign_id).is_none()
        };
        // Damaged since the start: put to one side now, so that its card's buttons work. When the check
        // can't decide, the campaign is still listed as damaged.
        let set_aside = if entries.iter().any(unread) {
            store.check_saved_data_again().unwrap_or(set_aside)
        } else {
            set_aside
        };
        Ok((entries, set_aside))
    };
    let (entries, set_aside) = ctx.store.call(read).await.map_err(store_error)?;
    let value = |entry: &CampaignIndexEntry| {
        let mut value = campaign_entry_value(entry);
        if let Some(object) = value.as_object_mut().filter(|_| entry.availability == DAMAGED_AVAILABILITY) {
            let damaged = set_aside.campaign(&entry.campaign_id);
            let packages = damaged.map_or(&[][..], |damaged| damaged.packages.as_slice());
            object.insert("damage".into(), damage_explanation(packages).into());
            // Importing the packages it names again puts the campaign right.
            object.insert("damaged_packages".into(), (!packages.is_empty()).into());
        }
        value
    };
    Ok(Json::Array(entries.iter().map(value).collect()))
}

/// What a damaged campaign's card says, and the refusal of any command for it. When an installed
/// package is the damage it is named, because importing it again puts that right.
pub fn damage_explanation(packages: &[DamagedPackage]) -> String {
    let names: Vec<String> =
        packages.iter().map(|package| format!("{} ({})", package.label, package.version)).collect();
    match names.as_slice() {
        [] => "This campaign's saved data is damaged, so it can't be opened. Your other campaigns are fine."
            .to_owned(),
        [name] => format!(
            "This campaign can't be opened because Sylvia's copy of {name} is damaged or missing. \
             Import that package again to put it right. Campaigns that don't use it are fine."
        ),
        names => format!(
            "This campaign can't be opened because Sylvia's copies of {} are damaged or missing. \
             Import those packages again to put it right. Campaigns that don't use them are fine.",
            names.join(" and ")
        ),
    }
}
