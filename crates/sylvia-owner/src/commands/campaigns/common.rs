//! What several campaign command files share: the refusal and failure replies, and the Campaign
//! Plan file the Builder writes, which saving a reusable Plan and finalizing construction both read.

use crate::commands::params::rejected;
use sylvia_base::{CodedResult, Json, JsonMap};

/// A Campaign Plan file's usability limit, in bytes.
pub(super) const MAX_CAMPAIGN_PLAN_BYTES: usize = 1024 * 1024;

/// A file step's failure: an internal error.
pub(super) fn os_failure(error: &std::io::Error) -> sylvia_base::CodedError {
    crate::desktop_update::storage::os_error(error)
}

/// A domain failure: a bad value or refusal as the owner's rejection, anything else its internal
/// error.
pub(super) fn domain_failure(error: sylvia_domain::DomainError) -> sylvia_base::CodedError {
    error.rejection().unwrap_or_else(|| {
        sylvia_base::CodedError::new("internal_error", error.message()).with_error_type(error.python_class())
    })
}

/// The readable Campaign Plan the Builder wrote, `campaigns/<campaign_id>/campaign-plan.md`.
pub(super) fn campaign_plan_text(storage_root: &std::path::Path, campaign_id: &str) -> CodedResult<String> {
    let path = storage_root.join("campaigns").join(campaign_id).join("campaign-plan.md");
    if !path.is_file() {
        return Err(rejected("Campaign plan file is missing"));
    }
    let unreadable = |_| rejected("Campaign plan file is not readable");
    if std::fs::metadata(&path).map_err(unreadable)?.len() > MAX_CAMPAIGN_PLAN_BYTES as u64 {
        return Err(rejected("Campaign plan file exceeds the usability limit"));
    }
    let bytes = std::fs::read(&path).map_err(unreadable)?;
    let text = String::from_utf8(bytes).map_err(|_| rejected("Campaign plan file is not valid UTF-8"))?;
    if sylvia_base::text::strip(&text).is_empty() {
        return Err(rejected("Campaign plan file is empty or unusable"));
    }
    Ok(text)
}

/// The optional structured Campaign Plan beside its readable rendering, `campaign-plan.json`.
pub(super) fn campaign_plan_payload(
    storage_root: &std::path::Path,
    campaign_id: &str,
) -> CodedResult<Option<JsonMap>> {
    let path = storage_root.join("campaigns").join(campaign_id).join("campaign-plan.json");
    // A broken link counts as no file.
    if std::fs::metadata(&path).is_err() {
        return Ok(None);
    }
    let unreadable = || rejected("Structured Campaign Plan is not readable");
    let too_large = || rejected("Structured Campaign Plan exceeds the usability limit");
    if !path.is_file() {
        return Err(too_large());
    }
    if std::fs::metadata(&path).map_err(|_| unreadable())?.len() > MAX_CAMPAIGN_PLAN_BYTES as u64 {
        return Err(too_large());
    }
    // JSON treats a carriage return between tokens as whitespace and refuses one inside a string,
    // so newlines need no translation.
    let bytes = std::fs::read(&path).map_err(|_| unreadable())?;
    let text = String::from_utf8(bytes).map_err(|_| unreadable())?;
    match sylvia_base::json::loads(&text) {
        Ok(Json::Object(value)) => Ok(Some(value)),
        Ok(_) => Err(rejected("Structured Campaign Plan must be an object")),
        Err(_) => Err(unreadable()),
    }
}

/// A model guidance decision's reply: its fields in declaration order.
pub(crate) fn model_guidance_value(
    decision: &sylvia_domain::model_capability::ModelGuidanceDecision,
) -> Json {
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
