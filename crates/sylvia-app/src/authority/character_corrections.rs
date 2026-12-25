//! What a rules update corrects on the characters that came with the game: which members of a
//! campaign's party the new version's corrections name, and which saved values change.
//!
//! The campaign's own record of where a member came from decides who a correction is for. A
//! character the player made, imported or copied has a file of its own, so none ever names it.

use super::actions::ActionError;
use crate::bundled_starter_characters::starter_file_prefixes;
use crate::campaign_library_selection::character_state_reference;
use serde_json::Number;
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{CampaignState, Participant};
use sylvia_domain::character_corrections::{
    field_path, parse_character_corrections, CharacterCorrection, Place, PlacedValue, VersionCorrections,
    CHARACTER_CORRECTIONS_BYTE_LIMIT, CHARACTER_CORRECTIONS_PATH,
};
use sylvia_domain::corrections::{value_at, CorrectedRecord, ValueCorrection};
use sylvia_domain::package_library::PackageManifest;
use sylvia_domain::player_changes::VersionChanges;
use sylvia_store::AuthorityStore;

type Outcome<T> = Result<T, ActionError>;

const CHANGED_SINCE: &str = "This character's value has changed since, so it stays as it is.";
const UNDESCRIBED: &str = "Something else is changing this value on this character, so it stays as it is.";
const DOES_NOT_FIT: &str =
    "The corrected value doesn't fit this campaign's saved character, so it stays as it is.";

/// The corrections `manifest` lists, the newest version's first. `None` when the file can't be read.
fn listed(store: &AuthorityStore, manifest: &PackageManifest) -> Option<Vec<VersionCorrections>> {
    if !manifest.files.iter().any(|file| file.path() == CHARACTER_CORRECTIONS_PATH) {
        return Some(Vec::new());
    }
    let (id, version, sha256) = manifest.identity();
    let limit = CHARACTER_CORRECTIONS_BYTE_LIMIT as i64;
    let bytes = store.package_file_bytes(id, version, sha256, CHARACTER_CORRECTIONS_PATH, limit).ok()??;
    parse_character_corrections(&bytes).ok()
}

/// Whether every value `prior` corrects, `incoming` still corrects at the same version. A campaign
/// that takes `incoming` without having had `prior` gets the correction from `incoming` alone.
pub(super) fn keeps_corrections(
    store: &AuthorityStore,
    prior: &PackageManifest,
    incoming: &PackageManifest,
) -> bool {
    let corrected = |manifest: &PackageManifest| -> BTreeSet<(String, String, Place, String)> {
        let versions = listed(store, manifest).unwrap_or_default();
        let each = versions.iter().flat_map(|entry| {
            entry.corrections.iter().flat_map(move |correction| {
                correction.characters.iter().flat_map(move |character| {
                    correction.values.iter().map(move |value| {
                        (entry.version.clone(), character.clone(), value.place, value.field.clone())
                    })
                })
            })
        });
        each.collect()
    };
    corrected(prior).is_subset(&corrected(incoming))
}

/// The corrections `incoming` has for the versions a campaign hasn't had, oldest first. `None` when
/// the file can't be read.
pub(super) fn corrections_due(
    store: &AuthorityStore,
    incoming: &PackageManifest,
    not_had: &[VersionChanges],
) -> Option<Vec<VersionCorrections>> {
    let mut due = listed(store, incoming)?;
    due.retain(|entry| not_had.iter().any(|told| told.version == entry.version));
    due.reverse();
    Some(due)
}

/// Where each member's record came from, as corrections name it.
struct Origins {
    /// The Plan or ready campaign the campaign was made from.
    plan_id: Option<String>,
    /// Each member's character file.
    files: BTreeMap<String, String>,
}

impl Origins {
    /// From how the campaign was made. A campaign without that record names no one.
    fn read(store: &AuthorityStore, campaign_id: &str) -> Self {
        let mut origins = Self { plan_id: None, files: BTreeMap::new() };
        let Ok(basis) = store.campaign_construction_basis(campaign_id) else { return origins };
        let text = |key: &str| basis.canonical_input.get(key).and_then(Json::as_str).map(str::to_owned);
        origins.plan_id = text("plan_id").or_else(|| text("template_id"));
        let party = basis.canonical_input.get("selected_party").and_then(Json::as_array);
        for member in party.into_iter().flatten() {
            let id = member.get("participant_id").and_then(Json::as_str);
            let file = member.pointer("/character_file/source_id").and_then(Json::as_str);
            if let (Some(id), Some(file)) = (id, file) {
                origins.files.insert(id.to_owned(), file.to_owned());
            }
        }
        origins
    }

    /// Whether one of `characters` is the file `participant_id` came from.
    fn named(&self, participant_id: &str, characters: &[String]) -> bool {
        let Some(file) = self.files.get(participant_id) else { return false };
        characters.iter().any(|character| match character.split_once('/') {
            Some((plan, id)) => self.plan_id.as_deref() == Some(plan) && file == id,
            None => starter_file_prefixes(character).iter().any(|prefix| file.starts_with(prefix.as_str())),
        })
    }
}

/// The namespace and dotted key the Ruleset keeps its characters' entities at.
pub(super) type EntitiesAt = Option<(String, Vec<String>)>;

pub(super) fn entities_at(store: &AuthorityStore, manifest: &PackageManifest) -> Outcome<EntitiesAt> {
    let (id, version, sha256) = manifest.identity();
    let reference = character_state_reference(store, id, version, sha256)?;
    let text = |key: &str| Some(reference.as_ref()?.get(key)?.as_str()?.to_owned());
    Ok(text("namespace").zip(text("key").map(|key| field_path(&key))))
}

/// A campaign's saved values while its corrections are worked out.
struct Records {
    sheets: BTreeMap<String, Json>,
    state: JsonMap,
    entities: EntitiesAt,
}

impl Records {
    /// The record and the path in it that `value`'s field is at, for one member.
    fn locate(
        &self,
        participant_id: &str,
        place: Place,
        field: &str,
    ) -> Option<(CorrectedRecord, Vec<String>)> {
        let field = field_path(field);
        match place {
            Place::Sheet => Some((CorrectedRecord::Sheet { participant_id: participant_id.into() }, field)),
            Place::State => {
                let (namespace, key) = self.entities.as_ref()?;
                let (first, rest) = key.split_first()?;
                let record = CorrectedRecord::State { namespace: namespace.clone(), key: first.clone() };
                let path = rest.iter().cloned().chain([participant_id.to_owned()]).chain(field).collect();
                Some((record, path))
            }
        }
    }

    fn record(&self, record: &CorrectedRecord) -> Option<&Json> {
        match record {
            CorrectedRecord::Sheet { participant_id } => self.sheets.get(participant_id),
            CorrectedRecord::State { namespace, key } => self.state.get(&format!("{namespace}.{key}")),
        }
    }

    fn held(&self, participant_id: &str, place: Place, field: &str) -> Option<&Json> {
        let (record, path) = self.locate(participant_id, place, field)?;
        value_at(self.record(&record)?, &path)
    }

    /// What `add` changes in one member's `field`: a missing or null value is 0 or an empty list, and
    /// what it is kept in is made with it. `None` for a member without the record, or with something
    /// else there.
    fn added(&self, participant_id: &str, place: Place, field: &str, add: &Json) -> Option<Added> {
        let (record, path) = self.locate(participant_id, place, field)?;
        let kept = self.record(&record)?;
        let own = path.len() - field_path(field).len();
        let missing = (own + 1..=path.len())
            .find(|end| value_at(kept, &path[..*end]).is_none_or(Json::is_null))
            .unwrap_or(path.len());
        value_at(kept, &path[..missing - 1])?.as_object()?;
        let was = value_at(kept, &path[..missing]).cloned();
        let now = with_added(value_at(kept, &path), add)?;
        if was.as_ref() == Some(&now) {
            return Some(Added::There);
        }
        let now = path[missing..]
            .iter()
            .rev()
            .fold(now, |inner, name| Json::Object(JsonMap::from_iter([(name.clone(), inner)])));
        Some(Added::Change(ValueCorrection { record, path: path[..missing].to_vec(), was, now: Some(now) }))
    }

    /// Whether one member holds everything `value`'s `while` asks for.
    fn applies(&self, participant_id: &str, value: &PlacedValue) -> bool {
        value.only_while.iter().all(|(field, expected)| {
            self.held(participant_id, value.place, field).unwrap_or(&Json::Null) == expected
        })
    }

    /// Write `corrections`, or undo them. Each was just read from these records.
    fn write(&mut self, corrections: &[ValueCorrection], undo: bool) {
        for correction in corrections {
            let record = match &correction.record {
                CorrectedRecord::Sheet { participant_id } => self.sheets.get_mut(participant_id),
                CorrectedRecord::State { namespace, key } => {
                    self.state.get_mut(&format!("{namespace}.{key}"))
                }
            };
            let done = record.is_some_and(|record| match undo {
                true => correction.undo(record),
                false => correction.apply(record),
            });
            debug_assert!(done, "a correction's value was read from the same record");
        }
    }
}

/// What an update corrects.
#[derive(Debug, Clone, Default)]
pub(super) struct Corrected {
    /// What the player is told, one entry per named character and correction.
    pub told: Vec<Json>,
    pub corrections: Vec<ValueCorrection>,
    /// The campaign state with the corrections, by its dotted identities.
    pub state: JsonMap,
}

/// The questions about a corrected record only the update can answer.
pub(super) trait Fits {
    /// Whether `participant` may be saved with `data`.
    fn sheet(&self, participant: &Participant, data: &JsonMap) -> Outcome<bool>;
    /// What is wrong with the saved state for the new version.
    fn state(&self, state: &JsonMap) -> Outcome<Vec<(String, String)>>;
}

/// Work out `due` on a campaign, changing nothing: which members each correction names, whether it
/// applies to them, and every value it then changes.
pub(super) fn correct_party(
    store: &AuthorityStore,
    campaign: &CampaignState,
    prior: &PackageManifest,
    due: &[VersionCorrections],
    fits: &dyn Fits,
) -> Outcome<Corrected> {
    let mut corrected = Corrected { state: campaign.state.clone(), ..Corrected::default() };
    if due.is_empty() {
        return Ok(corrected);
    }
    let origins = Origins::read(store, &campaign.campaign_id);
    let mut records = Records {
        sheets: campaign
            .participants
            .iter()
            .map(|member| (member.participant_id().to_owned(), Json::Object(member.data().clone())))
            .collect(),
        state: campaign.state.clone(),
        entities: entities_at(store, prior)?,
    };
    // What was already wrong with the saved state isn't a correction's doing.
    let known = fits.state(&records.state)?;
    for (entry, correction) in due.iter().flat_map(|e| e.corrections.iter().map(move |c| (e, c))) {
        for member in &campaign.participants {
            let member_id = member.participant_id();
            if !origins.named(member_id, &correction.characters) {
                continue;
            }
            let why = match decide(&records, member_id, correction) {
                Decision::AlreadyRight => continue,
                Decision::Leave(why) => Some(why),
                Decision::Change(changes) => {
                    records.write(&changes, false);
                    let sheet = records.sheets[member_id].as_object();
                    let kept = sheet.is_some_and(|data| data != member.data());
                    let fit = (!kept || fits.sheet(member, sheet.expect("a sheet is an object"))?)
                        && fits.state(&records.state)?.iter().all(|fault| known.contains(fault));
                    if fit {
                        corrected.corrections.extend(changes);
                        None
                    } else {
                        records.write(&changes.into_iter().rev().collect::<Vec<_>>(), true);
                        Some(DOES_NOT_FIT)
                    }
                }
            };
            let name = member.data().get("name").and_then(Json::as_str).unwrap_or(member_id);
            let mut told = JsonMap::new();
            told.insert("name".into(), name.into());
            told.insert("version".into(), entry.version.as_str().into());
            told.insert("reason".into(), correction.reason.as_str().into());
            told.insert("applied".into(), why.is_none().into());
            if let Some(why) = why {
                told.insert("why".into(), why.into());
            }
            corrected.told.push(Json::Object(told));
        }
    }
    corrected.state = records.state;
    Ok(corrected)
}

enum Decision {
    /// The member already holds the right value: there is nothing to tell.
    AlreadyRight,
    Leave(&'static str),
    Change(Vec<ValueCorrection>),
}

enum Added {
    /// The list names it already.
    There,
    Change(ValueCorrection),
}

/// Put `change` with `changes`. Two values added to one thing that wasn't there make it together.
fn put_added(changes: &mut Vec<ValueCorrection>, change: ValueCorrection) {
    let made = changes.iter_mut().find(|made| (&made.record, &made.path) == (&change.record, &change.path));
    match made {
        Some(made) => join(made.now.get_or_insert_default(), change.now.unwrap_or_default()),
        None => changes.push(change),
    }
}

fn join(into: &mut Json, more: Json) {
    match (into, more) {
        (Json::Object(into), Json::Object(more)) => {
            for (name, value) in more {
                join(into.entry(name).or_insert(Json::Null), value);
            }
        }
        (into, more) => *into = more,
    }
}

/// `held` with `add`: a number more, or a text on the list that lacks it. `None` when `held` is
/// something else.
fn with_added(held: Option<&Json>, add: &Json) -> Option<Json> {
    match (add, held.filter(|held| !held.is_null())) {
        (Json::Number(_), None) => Some(add.clone()),
        (Json::Number(more), Some(Json::Number(held))) => {
            let whole = held.as_i64().zip(more.as_i64()).and_then(|(held, more)| held.checked_add(more));
            let sum = whole.map(Number::from).or_else(|| Number::from_f64(held.as_f64()? + more.as_f64()?));
            sum.map(Json::Number)
        }
        (Json::String(_), None) => Some(Json::Array(vec![add.clone()])),
        (Json::String(_), Some(Json::Array(items))) => {
            let new = (!items.contains(add)).then(|| add.clone());
            Some(items.iter().cloned().chain(new).collect())
        }
        _ => None,
    }
}

/// Every place the correction names and the member has must be as one of its values says, and all of
/// them must hold the earlier value: then all of them change. Every place is read before any is
/// written, so one place's new value is never another's earlier one.
fn decide(records: &Records, member_id: &str, correction: &CharacterCorrection) -> Decision {
    let mut changes = Vec::new();
    let mut right = 0;
    for (at, value) in correction.values.iter().enumerate() {
        let same = |other: &&PlacedValue| (other.place, &other.field) == (value.place, &value.field);
        if correction.values[..at].iter().any(|earlier| same(&earlier)) {
            continue;
        }
        let held = records.held(member_id, value.place, &value.field);
        let holds =
            correction.values[at..].iter().filter(same).find(|value| records.applies(member_id, value));
        if let Some(add) = holds.and_then(|value| value.add.as_ref()) {
            match records.added(member_id, value.place, &value.field, add) {
                Some(Added::Change(change)) => put_added(&mut changes, change),
                Some(Added::There) => {}
                None => return Decision::Leave(UNDESCRIBED),
            }
            continue;
        }
        let Some(held) = held else {
            if at == 0 {
                return Decision::Leave(CHANGED_SINCE);
            }
            continue;
        };
        match holds {
            Some(PlacedValue { keep: true, .. }) => {}
            Some(PlacedValue { was: Some(was), now: Some(now), .. }) if held == was => {
                let Some((record, path)) = records.locate(member_id, value.place, &value.field) else {
                    continue;
                };
                changes.push(ValueCorrection {
                    record,
                    path,
                    was: Some(was.clone()),
                    now: Some(now.clone()),
                });
            }
            Some(PlacedValue { now, .. }) if Some(held) == now.as_ref() => right += 1,
            _ => return Decision::Leave(if at == 0 { CHANGED_SINCE } else { UNDESCRIBED }),
        }
    }
    match (changes.is_empty(), right) {
        (true, _) => Decision::AlreadyRight,
        (false, 0) => Decision::Change(changes),
        _ => Decision::Leave(UNDESCRIBED),
    }
}
