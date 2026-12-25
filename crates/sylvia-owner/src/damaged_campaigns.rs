//! The owner's half of a damaged campaign (`sylvia_store::set_aside`): every command for one is
//! refused but those that repair, keep or delete it, and damage met while Sylvia runs is looked
//! into at once, so the player goes on with the rest.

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
    let set_aside = ctx.store.damage().set_aside();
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
            let message = sylvia_commands::campaign_reads::damage_explanation(&damaged);
            Err(CodedError::new(CAMPAIGN_DAMAGED, message).with_error_type("CommandRejected"))
        }
    }
}

/// Whether a refused command may run again by itself once what is damaged was decided again. One
/// that asks a model isn't asked twice: its failed attempt is in the chat, with Retry.
pub(crate) fn runs_again(method: Method) -> bool {
    !matches!(
        method,
        Method::SubmitSessionInput
            | Method::ManualRetrySession
            | Method::StartDmSession
            | Method::CharacterChat
            | Method::SendCharacterChatMessage
    )
}

/// What deciding again found, for the reply that is written next.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    /// Campaigns newly set aside.
    pub campaigns: usize,
    /// Damaged packages written back from the installation.
    pub packages: usize,
}

/// What came of the damage met since the owner started.
#[derive(Debug, Default)]
pub struct Decided {
    /// How much damage the store had met when what is damaged was last decided.
    met: tokio::sync::Mutex<u64>,
    found: std::sync::Mutex<Found>,
}

impl Decided {
    fn add(&self, campaigns: usize, packages: usize) {
        let mut found = self.found.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        found.campaigns += campaigns;
        found.packages += packages;
    }

    /// What was found since this was last asked.
    pub fn take(&self) -> Found {
        std::mem::take(&mut *self.found.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}

/// Decide again what is damaged when store work has met damage since it was last decided. A reply
/// being told in a campaign that is now set aside stops as Stop stops it, so what was already told
/// stays in its story. Every caller waits for the one check.
pub(crate) async fn decide_again(ctx: &DispatchContext) {
    let mut decided = ctx.damage.met.lock().await;
    let damage = ctx.store.damage();
    let met = damage.met();
    if *decided == met {
        return;
    }
    let before = damage.set_aside();
    let bundled = std::sync::Arc::clone(&ctx.bundled);
    // A check that can't decide, because the rest is damaged too, leaves things as they were.
    let put_back = ctx
        .store
        .call(move |store| {
            let decided = store.check_saved_data_again().and_then(|_| put_back_bundled(store, &bundled));
            Ok(decided.unwrap_or(0))
        })
        .await
        .unwrap_or(0);
    *decided = met;
    let mut campaigns = 0;
    for campaign in damage.set_aside().campaigns() {
        if before.campaign(&campaign.campaign_id).is_none() {
            campaigns += 1;
            ctx.leases.stop_campaign(&campaign.campaign_id).await;
        }
    }
    ctx.damage.add(campaigns, put_back);
}

/// Follow the store for as long as the owner serves: damage met where no command reports it, such
/// as a read the GM makes during a reply, is decided too.
pub(crate) async fn follow(ctx: DispatchContext) {
    loop {
        ctx.store.damage().meeting().await;
        decide_again(&ctx).await;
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
