//! What the new version's own `after_update` tool changes on a campaign's characters when it takes a
//! rules update: values an earlier version kept somewhere else, or not at all.
//!
//! The Ruleset says what moves; this only runs its tool, once for each character, and lists the values
//! that differ. The activation writes them with the new rules, in one transaction, so a character is
//! never left between the two.

use super::actions::ActionError;
use super::character_corrections::{entities_at, Corrected, Fits};
use crate::character_building::{Character, Rules};
use sylvia_base::Json;
use sylvia_domain::authority::{CampaignState, Participant};
use sylvia_domain::corrections::{value_at, values_changed, CorrectedRecord, ValueCorrection};
use sylvia_domain::package_library::PackageManifest;
use sylvia_store::AuthorityStore;

type Outcome<T> = Result<T, ActionError>;

/// The characters the step was for, by the name the player knows them by.
#[derive(Debug, Default)]
pub(super) struct Settled {
    /// Whose saved values change.
    pub updated: Vec<String>,
    /// Who stays as they were, and what the Ruleset got wrong.
    pub left: Vec<(String, String)>,
}

/// Run `incoming`'s step on every character of the campaign, after its corrections, and add what it
/// changes to `corrected`. A character the step fails on, or whose result can't be saved, keeps every
/// value it had, and the update goes on.
pub(super) fn settle_party(
    store: &AuthorityStore,
    campaign: &CampaignState,
    (prior, incoming): (&PackageManifest, &PackageManifest),
    runtime: &[u8],
    corrected: &mut Corrected,
    fits: &dyn Fits,
) -> Outcome<Settled> {
    let mut settled = Settled::default();
    let artifact = incoming.participant_artifacts.first();
    let Ok(rules) = Rules::load(&incoming.package_id, runtime, artifact) else { return Ok(settled) };
    if rules.declaration().after_update.is_none() {
        return Ok(settled);
    }
    let Some((namespace, key)) = entities_at(store, prior)? else { return Ok(settled) };
    let Some((first, rest)) = key.split_first() else { return Ok(settled) };
    let entities = CorrectedRecord::State { namespace: namespace.clone(), key: first.clone() };
    let held = format!("{namespace}.{first}");
    let known = fits.state(&corrected.state)?;
    let shared = corrected.state.get(&format!("{}.state", incoming.package_id)).cloned();
    for member in &campaign.participants {
        let ours = member.package_id() == incoming.package_id
            && member.kind() == rules.declaration().participant_kind;
        let path: Vec<String> = rest.iter().cloned().chain([member.participant_id().to_owned()]).collect();
        let state = corrected.state.get(&held).and_then(|record| value_at(record, &path));
        let (true, Some(state)) = (ours, state) else { continue };
        let before = Character {
            data: sheet(member, &corrected.corrections),
            state: state.clone(),
            ..rules.blank_character()
        };
        let name = member.data().get("name").and_then(Json::as_str).unwrap_or(member.participant_id());
        let after = match rules.after_update(&before, shared.as_ref().unwrap_or(&Json::Null)) {
            Ok(after) if after == before => continue,
            Ok(after) => after,
            Err(fault) => {
                settled.left.push((name.to_owned(), fault));
                continue;
            }
        };
        let on_sheet = CorrectedRecord::Sheet { participant_id: member.participant_id().to_owned() };
        let mut changes = values_changed(&on_sheet, &[], &before.data, &after.data);
        let moved = values_changed(&entities, &path, &before.state, &after.state);
        let mut next = corrected.state.clone();
        let written =
            next.get_mut(&held).is_some_and(|record| moved.iter().all(|change| change.apply(record)));
        let sheet_fits = changes.is_empty()
            || match after.data.as_object() {
                Some(data) => fits.sheet(member, data)?,
                None => false,
            };
        if written && sheet_fits && fits.state(&next)?.iter().all(|fault| known.contains(fault)) {
            changes.extend(moved);
            corrected.state = next;
            corrected.corrections.extend(changes);
            settled.updated.push(name.to_owned());
        } else {
            settled.left.push((name.to_owned(), "The result doesn't fit the saved character.".to_owned()));
        }
    }
    Ok(settled)
}

/// `member`'s sheet with the corrections it already has.
fn sheet(member: &Participant, corrections: &[ValueCorrection]) -> Json {
    let mut data = Json::Object(member.data().clone());
    for correction in corrections {
        let own = matches!(&correction.record,
            CorrectedRecord::Sheet { participant_id } if participant_id == member.participant_id());
        if own {
            let applied = correction.apply(&mut data);
            debug_assert!(applied, "a correction's value was read from this sheet");
        }
    }
    data
}
