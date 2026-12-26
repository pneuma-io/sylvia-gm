//! The owner's half of a damaged campaign (`sylvia_store::set_aside`): every command for one is
//! refused but those that keep a copy of it or delete it, and a damaged package that ships with
//! this Sylvia is written back at start-up.

use crate::dispatch_types::DispatchContext;
use crate::method::Method;
use sylvia_app::bundled_packages::BundledPackages;
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_store::{AuthorityStore, StoreResult};

/// The code of the refusal, by which the page goes to the campaign's card.
pub const CAMPAIGN_DAMAGED: &str = "campaign_damaged";

/// Refuse a command for a campaign set aside, named directly or through its session, reads
/// included. [`Method::answers_damaged`] lists the ones that work on it.
pub(crate) async fn refuse_damaged(
    ctx: &DispatchContext,
    method: Method,
    params: &JsonMap,
) -> CodedResult<()> {
    let set_aside = ctx.store.set_aside();
    if set_aside.campaigns().is_empty() || method.answers_damaged() {
        return Ok(());
    }
    let campaign_id = match (params.get("campaign_id"), params.get("session_id")) {
        (Some(Json::String(campaign_id)), _) => Some(campaign_id.clone()),
        (_, Some(Json::String(session_id))) => {
            let session_id = session_id.clone();
            let campaign =
                ctx.store.call(move |store| store.set_aside_campaign_of_session(&session_id)).await;
            campaign.map_err(crate::commands::params::store_error)?
        }
        _ => None,
    };
    match campaign_id.and_then(|campaign_id| set_aside.campaign(&campaign_id).cloned()) {
        None => Ok(()),
        Some(damaged) => {
            let message = sylvia_commands::campaign_reads::damage_explanation(&damaged.packages);
            Err(CodedError::new(CAMPAIGN_DAMAGED, message).with_error_type("CommandRejected"))
        }
    }
}

/// Write each damaged package that ships with this Sylvia, at that exact version and content, back
/// from the installation. Returns how many.
pub fn put_back_bundled(store: &AuthorityStore, bundled: &BundledPackages) -> StoreResult<usize> {
    let mut written = 0;
    for archive in [
        BundledPackages::bundled_srd_archive,
        BundledPackages::bundled_rift_archive,
        BundledPackages::bundled_riichi_archive,
    ] {
        if store.set_aside().packages().is_empty() {
            return Ok(written);
        }
        // An installation that lacks one of its own files is no reason to refuse the start.
        let Ok(archive) = archive(bundled) else { continue };
        let Ok(admitted) = sylvia_domain::package_archive::admit_package_archive(&archive) else { continue };
        written += store.restore_damaged_packages(&admitted)?.len();
    }
    Ok(written)
}
