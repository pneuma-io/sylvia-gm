//! Character portraits: which characters in a campaign have one, and the image itself. A portrait is
//! one of the ready-made ones (`app-data/portraits`) or the picture an imported character came with
//! ([`crate::character_card_import::imported_portrait`]), which always goes first.
//!
//! [`campaign_cast`] reads a campaign's cast on the store thread, and [`portraits_for`] answers who
//! in it has art, by id, with each image's frame and never the image. [`portrait_image`] reads one
//! image by its art id. Neither of those two touches the store.
//!
//! A character is matched by id first: its Character File id, the Setting file its source names, or
//! an id equal to an SRD form id, a Setting file's name or an art id. A name is the last resort, and
//! only a unique exact name in the campaign's own scope counts: the Plan's characters, then the
//! Setting's NPCs, its creatures, then the SRD forms. Anything uncertain shows initials. Portraits
//! add nothing to what is sent to the model.

use crate::bundled::index::BundledPackages;
use crate::character_card_import::imported_portrait;
use crate::character_pictures::removed;
use crate::character_profiles::{load_character_profile, PlayerLooks};
use crate::no_ruleset_party::PARTY_INPUT_KEY;
use crate::reusable_participants::{kept_picture, source_profile_id};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use sylvia_base::hash::sha256_hex;
use sylvia_base::Json;
use sylvia_domain::authority::CampaignConstructionBasis;
use sylvia_store::snapshots::DisplayQuery;
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult};

/// The catalogue's format.
pub const CATALOGUE_FORMAT_ID: &str = "sylvia-gm-portrait-catalogue";
/// The catalogue file in the portraits folder.
pub const CATALOGUE_FILE: &str = "catalogue.json";
/// No shipped portrait is larger.
pub const IMAGE_BYTE_LIMIT: u64 = 64 * 1024;

/// One shipped portrait.
#[derive(Debug, Clone, PartialEq)]
pub struct Portrait {
    pub id: String,
    pub name: String,
    pub file: String,
    pub sha256: String,
    pub frame: Frame,
    /// The Setting it belongs to, if any.
    setting_id: Option<String>,
    /// The Plan it belongs to, if any.
    plan_id: Option<String>,
    subjects: Vec<Subject>,
}

/// The point of a portrait that stays in view (0 to 1 across and down) and how far it is zoomed in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

/// A character card's picture is usually a tall one with the face near the top.
const IMPORTED_FRAME: Frame = Frame { x: 0.5, y: 0.15, zoom: 1.0 };

/// What a portrait depicts, named by id where the content has one.
#[derive(Debug, Clone, PartialEq)]
enum Subject {
    /// A bundled SRD starter character: its id.
    Starter(String),
    /// A bundled Character File: its id.
    CharacterFile(String),
    /// A Setting file, and the person's name when the file holds several.
    SettingFile { path: String, name: Option<String> },
    /// An SRD creature form id.
    SrdForm(String),
    /// A character the Plan names.
    PlanName(String),
}

/// The shipped portraits, read once. A missing or malformed catalogue has none.
#[derive(Debug, Default)]
pub struct PortraitCatalogue {
    portraits: Vec<Portrait>,
    by_id: BTreeMap<String, usize>,
    /// `participant-<24 hex>-` prefixes of the bundled starters' Character File ids.
    starter_prefixes: BTreeMap<String, usize>,
}

impl PortraitCatalogue {
    /// The catalogue in `text`, or `None` when it is not a portrait catalogue.
    pub fn parse(text: &str) -> Option<Self> {
        let root = serde_json::from_str::<Json>(text).ok()?;
        if root.get("format_id").and_then(Json::as_str) != Some(CATALOGUE_FORMAT_ID)
            || root.get("format_version").and_then(Json::as_i64) != Some(1)
        {
            return None;
        }
        let mut catalogue = Self::default();
        for entry in root.get("portraits")?.as_array()? {
            let Some(portrait) = parse_portrait(entry) else { continue };
            if catalogue.by_id.contains_key(&portrait.id) {
                continue;
            }
            let index = catalogue.portraits.len();
            for subject in &portrait.subjects {
                if let Subject::Starter(id) = subject {
                    for operation in ["bundled-srd-starter", "bundled-srd-starter-companion"] {
                        let suffix = &sha256_hex(format!("{operation}-{id}").as_bytes())[..24];
                        catalogue.starter_prefixes.insert(format!("participant-{suffix}-"), index);
                    }
                }
            }
            catalogue.by_id.insert(portrait.id.clone(), index);
            catalogue.portraits.push(portrait);
        }
        Some(catalogue)
    }

    /// The catalogue in `folder`, or an empty one.
    pub fn read(folder: &Path) -> Self {
        std::fs::read_to_string(folder.join(CATALOGUE_FILE))
            .ok()
            .and_then(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.portraits.is_empty()
    }

    pub fn len(&self) -> usize {
        self.portraits.len()
    }

    /// The portrait with this art id.
    pub fn get(&self, art_id: &str) -> Option<&Portrait> {
        self.by_id.get(art_id).map(|index| &self.portraits[*index])
    }
}

fn parse_portrait(entry: &Json) -> Option<Portrait> {
    let id = entry.get("id")?.as_str()?.to_owned();
    let name = entry.get("name")?.as_str()?.to_owned();
    let image = entry.get("portrait")?;
    let file = image.get("file")?.as_str()?.to_owned();
    // The file is the art id's own name: nothing else is ever read.
    if file != format!("{id}.webp") || !plain_id(&id) {
        return None;
    }
    let sha256 = image.get("sha256")?.as_str()?.to_owned();
    let frame = image.get("frame")?;
    let number = |key: &str| frame.get(key)?.as_f64().filter(|value| value.is_finite());
    let frame = Frame { x: number("x")?, y: number("y")?, zoom: number("zoom")? };
    let scope = entry.get("scope")?.as_object()?;
    let text = |key: &str| scope.get(key).and_then(Json::as_str).map(str::to_owned);
    let mut subjects = Vec::new();
    for subject in entry.get("subjects")?.as_array()? {
        let kind = subject.get("kind").and_then(Json::as_str);
        let field = |key: &str| subject.get(key).and_then(Json::as_str).map(str::to_owned);
        subjects.push(match kind? {
            "starter" => Subject::Starter(field("id")?),
            "character_file" => Subject::CharacterFile(field("id")?),
            "setting_file" => Subject::SettingFile { path: field("path")?, name: field("name") },
            "srd_form" => Subject::SrdForm(field("id")?),
            "plan_subject" => Subject::PlanName(field("name")?),
            _ => continue,
        });
    }
    Some(Portrait {
        id,
        name,
        file,
        sha256,
        frame,
        setting_id: text("campaign_setting_id"),
        plan_id: text("plan_id"),
        subjects,
    })
}

/// Lowercase letters and digits joined by single hyphens or underscores (an SRD form id's): safe as
/// a file name.
fn plain_id(id: &str) -> bool {
    let separator = |b: u8| b == b'-' || b == b'_';
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 128
        && bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || separator(*b))
        && !separator(bytes[0])
        && !separator(bytes[bytes.len() - 1])
        && !bytes.windows(2).any(|pair| separator(pair[0]) && separator(pair[1]))
}

/// One character in a campaign's cast, as the page knows them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CastMember {
    /// The id the page uses: a participant id, an entity id or a record id.
    pub id: String,
    pub name: Option<String>,
    /// The Character File a party member was made from.
    pub character_file_id: Option<String>,
    /// The art id of the picture it was imported with.
    pub imported_art: Option<String>,
    /// The saved character that picture is of.
    pub character_id: Option<String>,
    /// The Setting file the character's source names.
    pub source_path: Option<String>,
    /// Ids the character's state gives for what it is (`created_form_id`, `source`).
    pub kind_ids: Vec<String>,
    /// Matched only by id: a party member.
    pub id_only: bool,
}

/// A campaign's cast and where it is set.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cast {
    /// The campaign's Setting package ids.
    pub setting_ids: BTreeSet<String>,
    /// The bundled Plan the campaign was started from, if any.
    pub plan_id: Option<String>,
    pub members: Vec<CastMember>,
}

/// Who in a cast has a portrait: each character's art id by its id, by its name where that name
/// names one portrait only, and each of those portraits' frames. Never an image.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CastPortraits {
    pub actors: BTreeMap<String, String>,
    pub speakers: BTreeMap<String, String>,
    pub frames: BTreeMap<String, Frame>,
}

impl CastPortraits {
    /// The owner's answer: `{campaign_id, actors: {id: art id}, speakers: {name: art id}, art: {art
    /// id: {frame: {x, y, zoom}}}}`.
    pub fn to_reply(&self, campaign_id: &str) -> Json {
        let art: BTreeMap<&str, Json> = self
            .frames
            .iter()
            .map(|(id, frame)| {
                (id.as_str(), json!({"frame": {"x": frame.x, "y": frame.y, "zoom": frame.zoom}}))
            })
            .collect();
        json!({"campaign_id": campaign_id, "actors": self.actors, "speakers": self.speakers, "art": art})
    }
}

/// Who in `cast` has a portrait.
pub fn resolve(catalogue: &PortraitCatalogue, cast: &Cast) -> CastPortraits {
    let in_scope: Vec<usize> = (0..catalogue.portraits.len())
        .filter(|index| {
            let portrait = &catalogue.portraits[*index];
            portrait.setting_id.as_ref().is_none_or(|setting| cast.setting_ids.contains(setting))
                && portrait.plan_id.as_ref().is_none_or(|plan| cast.plan_id.as_ref() == Some(plan))
        })
        .collect();
    let mut actors = BTreeMap::new();
    let mut names: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut frames = BTreeMap::new();
    for member in &cast.members {
        let (art_id, frame) = match &member.imported_art {
            Some(art_id) => (art_id.clone(), IMPORTED_FRAME),
            None => {
                let Some(index) = match_member(catalogue, &in_scope, member) else { continue };
                (catalogue.portraits[index].id.clone(), catalogue.portraits[index].frame)
            }
        };
        actors.insert(member.id.clone(), art_id.clone());
        if let Some(name) = member.name.as_deref().map(str::trim).filter(|name| !name.is_empty()) {
            names
                .entry(name.to_owned())
                .and_modify(|seen| {
                    if seen.as_deref() != Some(art_id.as_str()) {
                        *seen = None;
                    }
                })
                .or_insert_with(|| Some(art_id.clone()));
        }
        frames.insert(art_id, frame);
    }
    let speakers = names.into_iter().filter_map(|(name, art)| art.map(|art| (name, art))).collect();
    CastPortraits { actors, speakers, frames }
}

/// The one portrait among `found`, or none when there are none or several.
fn unique(found: BTreeSet<usize>) -> Option<Option<usize>> {
    match found.len() {
        0 => None,
        1 => Some(found.into_iter().next()),
        _ => Some(None),
    }
}

fn match_member(catalogue: &PortraitCatalogue, in_scope: &[usize], member: &CastMember) -> Option<usize> {
    let portraits = &catalogue.portraits;
    // 1. The Character File a party member was made from.
    if let Some(file_id) = &member.character_file_id {
        let found: BTreeSet<usize> = in_scope
            .iter()
            .copied()
            .filter(|index| {
                portraits[*index]
                    .subjects
                    .iter()
                    .any(|s| matches!(s, Subject::CharacterFile(id) if id == file_id))
            })
            .collect();
        if let Some(found) = unique(found) {
            return found;
        }
        if let Some((prefix, index)) = catalogue.starter_prefixes.range(..=file_id.clone()).next_back() {
            let rest = file_id.strip_prefix(prefix.as_str());
            if rest.is_some_and(|rest| rest.len() == 16 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
                && in_scope.contains(index)
            {
                return Some(*index);
            }
        }
    }
    if member.id_only {
        return None;
    }
    // 2. The Setting file the character's source names.
    if let Some(path) = &member.source_path {
        let found: BTreeSet<usize> = in_scope
            .iter()
            .copied()
            .filter(|index| {
                portraits[*index].subjects.iter().any(|s| match s {
                    Subject::SettingFile { path: own, name } => {
                        own == path
                            && name.as_ref().is_none_or(|name| {
                                member.name.as_deref().is_some_and(|given| same_name(given, name))
                            })
                    }
                    _ => false,
                })
            })
            .collect();
        if let Some(found) = unique(found) {
            return found;
        }
    }
    // 3. An id equal to an art id, an SRD form id or a Setting file's name.
    let mut keys: Vec<&str> = member.kind_ids.iter().map(String::as_str).collect();
    keys.push(&member.id);
    let stripped = strip_count_suffix(&member.id);
    if stripped != member.id {
        keys.push(stripped);
    }
    for key in keys {
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let found: BTreeSet<usize> = in_scope
            .iter()
            .copied()
            .filter(|index| {
                let portrait = &portraits[*index];
                portrait.id == key
                    || portrait.subjects.iter().any(|s| match s {
                        Subject::SrdForm(id) => id == key,
                        // A file holding several people is never matched by its name alone.
                        Subject::SettingFile { path, name: None } => setting_file_stem(path) == Some(key),
                        _ => false,
                    })
            })
            .collect();
        if let Some(found) = unique(found) {
            return found;
        }
    }
    // 4. A unique exact name, tier by tier.
    let name = member.name.as_deref()?;
    let wanted = name_key(name);
    if wanted.is_empty() {
        return None;
    }
    let tiers: [fn(&Portrait, &str) -> bool; 4] = [
        |portrait, wanted| {
            portrait.subjects.iter().any(|s| matches!(s, Subject::PlanName(name) if name_key(name) == wanted))
        },
        |portrait, wanted| {
            portrait
                .subjects
                .iter()
                .any(|s| matches!(s, Subject::SettingFile { path, .. } if path.starts_with("npcs/")))
                && named(portrait, wanted)
        },
        |portrait, wanted| {
            portrait
                .subjects
                .iter()
                .any(|s| matches!(s, Subject::SettingFile { path, .. } if !path.starts_with("npcs/")))
                && named(portrait, wanted)
        },
        |portrait, wanted| {
            portrait.subjects.iter().any(|s| matches!(s, Subject::SrdForm(_))) && named(portrait, wanted)
        },
    ];
    for tier in tiers {
        let found: BTreeSet<usize> =
            in_scope.iter().copied().filter(|index| tier(&portraits[*index], &wanted)).collect();
        if let Some(found) = unique(found) {
            return found;
        }
    }
    None
}

/// The person a Setting file portrait shows is named `wanted`: the subject's own name when the file
/// holds several, otherwise the portrait's.
fn named(portrait: &Portrait, wanted: &str) -> bool {
    let subject_names: Vec<&str> = portrait
        .subjects
        .iter()
        .filter_map(|s| match s {
            Subject::SettingFile { name: Some(name), .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    if subject_names.is_empty() {
        name_key(&portrait.name) == wanted
    } else {
        subject_names.iter().any(|name| name_key(name) == wanted)
    }
}

/// `content/monsters/rifthound.md` → `rifthound`.
fn setting_file_stem(path: &str) -> Option<&str> {
    path.rsplit('/').next()?.strip_suffix(".md")
}

/// `goblin-2` or `goblin_2` → `goblin`.
fn strip_count_suffix(id: &str) -> &str {
    let trimmed = id.trim_end_matches(|c: char| c.is_ascii_digit());
    if trimmed.len() == id.len() {
        return id;
    }
    trimmed.strip_suffix(['-', '_']).filter(|rest| !rest.is_empty()).unwrap_or(id)
}

/// Names compare without case, surrounding space or a trailing count (`Goblin 2`, `Goblin #2`).
fn name_key(name: &str) -> String {
    let name = name.trim();
    let without_count = match name.rsplit_once(char::is_whitespace) {
        Some((head, tail))
            if !tail.is_empty()
                && tail.trim_start_matches('#').chars().all(|c| c.is_ascii_digit())
                && !tail.trim_start_matches('#').is_empty() =>
        {
            head.trim_end()
        }
        _ => name,
    };
    without_count.to_lowercase()
}

fn same_name(left: &str, right: &str) -> bool {
    name_key(left) == name_key(right)
}

/// The campaign's cast, read in one store call: its current display state (without engine-private
/// state), how it was made, and its player-known continuity entities. Reads no file.
pub async fn campaign_cast(store: &StoreHandle, campaign_id: &str) -> StoreResult<Cast> {
    let _operation = store.operation()?;
    sylvia_domain::authority::validate_authority_identity(campaign_id, "Campaign identity", false)?;
    let campaign = campaign_id.to_owned();
    store.call(move |store| cast_on(store, &campaign)).await
}

/// The key of a party member's Character File, in how a campaign was made, that holds the art id of the
/// picture it was imported with.
pub const PICTURE_INPUT_KEY: &str = "picture";
/// Beside it: the saved character the picture is of, so the campaign follows the player's choice about
/// it ([`crate::character_pictures`]).
pub const CHARACTER_INPUT_KEY: &str = "pictured_character";

/// Write the imported picture of each Character File in a new campaign's party into how the campaign is
/// made, so it stays the campaign's own whatever leaves the library.
pub fn record_pictures(storage_root: &Path, selected_party: &mut [Json]) {
    for member in selected_party {
        let file = member.pointer("/character_file/source_id").and_then(Json::as_str);
        let Some(file) = file.map(str::to_owned) else { continue };
        if let Some(art) = file_picture(storage_root, &file) {
            member["character_file"][PICTURE_INPUT_KEY] = art.into();
            if let Some(character) = source_profile_id(storage_root, &file) {
                member["character_file"][CHARACTER_INPUT_KEY] = character.into();
            }
        }
    }
}

/// The picture a library file has: its saved character's, or the one it keeps once that is deleted.
fn file_picture(storage_root: &Path, file: &str) -> Option<String> {
    match source_profile_id(storage_root, file)
        .and_then(|id| load_character_profile(storage_root, &id, None).ok())
    {
        Some(character) => character.looks().portrait,
        None => kept_picture(storage_root, file),
    }
}

/// The imported pictures a campaign's party was made with, shown or taken off.
pub async fn party_pictures(store: &StoreHandle, campaign_id: &str) -> Vec<RecordedPicture> {
    let campaign = campaign_id.to_owned();
    let basis = store.call(move |store| store.campaign_construction_basis(&campaign)).await;
    basis.map(|basis| recorded_pictures(&basis).into_values().collect()).unwrap_or_default()
}

/// An imported picture in how a campaign was made.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedPicture {
    pub art_id: String,
    /// The saved character it is of. `None` in a campaign with a ruleset from before it was recorded.
    pub character: Option<String>,
}

/// The imported pictures in how a campaign was made, by the member's id in the campaign. A No Ruleset
/// party holds its cards whole; the others hold the ids ([`record_pictures`]).
fn recorded_pictures(basis: &CampaignConstructionBasis) -> BTreeMap<String, RecordedPicture> {
    let picture = |art_id: String, character: &Json| RecordedPicture {
        art_id,
        character: character.as_str().map(str::to_owned),
    };
    let party = |key| basis.canonical_input.get(key).and_then(Json::as_array).into_iter().flatten();
    let cards = party(PARTY_INPUT_KEY).filter_map(|member| {
        let card = member.get("card")?;
        let art = PlayerLooks::of(|key| card["profile"].get(key)).portrait?;
        Some((member["record_id"].as_str()?, picture(art, &card["artifact_id"])))
    });
    let files = party("selected_party").filter_map(|member| {
        let file = member.get("character_file")?;
        let art = file.get(PICTURE_INPUT_KEY)?.as_str()?.to_owned();
        Some((member["participant_id"].as_str()?, picture(art, &file[CHARACTER_INPUT_KEY])))
    });
    cards.chain(files).map(|(id, picture)| (id.to_owned(), picture)).collect()
}

/// Who in `cast` has a portrait, as [`resolve`] answers. Reads the catalogue and the bundled Plan's
/// starting entities once each, then answers from memory, and the saved characters the party was
/// made from (none without a `storage_root`): call it off the store thread.
pub fn portraits_for(
    bundled: &BundledPackages,
    storage_root: Option<&Path>,
    mut cast: Cast,
) -> CastPortraits {
    if let Some(storage_root) = storage_root {
        let removed = removed(storage_root);
        for member in &mut cast.members {
            if let Some(file) = member.character_file_id.as_deref() {
                if member.imported_art.is_none() {
                    member.imported_art = file_picture(storage_root, file);
                }
                if member.character_id.is_none() && !removed.is_empty() {
                    member.character_id = source_profile_id(storage_root, file);
                }
            }
            if member.character_id.as_ref().is_some_and(|id| removed.contains(id)) {
                member.imported_art = None;
            }
        }
    }
    if let Some(plan_id) = cast.plan_id.clone() {
        let sources = plan_sources(bundled, &plan_id);
        for member in cast.members.iter_mut().filter(|member| !member.id_only && member.source_path.is_none())
        {
            member.source_path = sources.get(&member.id).cloned();
        }
    }
    resolve(bundled.portrait_catalogue(), &cast)
}

fn cast_on(store: &AuthorityStore, campaign_id: &str) -> StoreResult<Cast> {
    let snapshot = store.display_snapshot(campaign_id, &DisplayQuery::default())?;
    let state = &snapshot.state;
    let mut cast = Cast {
        setting_ids: sylvia_domain::package_library::campaign_setting_entries(&state.package_lock)
            .iter()
            .map(|entry| entry.package_id().to_owned())
            .collect(),
        ..Cast::default()
    };
    // The party's Character Files, from how the campaign was made. A campaign without that record
    // keeps initials for its party.
    let mut character_files: BTreeMap<String, String> = BTreeMap::new();
    let mut imported: BTreeMap<String, RecordedPicture> = BTreeMap::new();
    if let Ok(basis) = store.campaign_construction_basis(campaign_id) {
        let input = &basis.canonical_input;
        cast.plan_id = ["plan_id", "template_id"]
            .iter()
            .find_map(|key| input.get(*key).and_then(Json::as_str))
            .filter(|id| plain_id(id))
            .map(str::to_owned);
        if let Some(Json::Array(party)) = input.get("selected_party") {
            for member in party {
                let participant = member.get("participant_id").and_then(Json::as_str);
                let source = member.pointer("/character_file/source_id").and_then(Json::as_str);
                if let (Some(participant), Some(source)) = (participant, source) {
                    character_files.insert(participant.to_owned(), source.to_owned());
                }
            }
        }
        imported = recorded_pictures(&basis);
    }
    let private =
        crate::authority::snapshots::engine_private_keys(store, &state.package_lock).unwrap_or_default();
    let mut seen = BTreeSet::new();
    for participant in &state.participants {
        let id = participant.participant_id().to_owned();
        seen.insert(id.clone());
        cast.members.push(CastMember {
            name: participant.data().get("name").and_then(Json::as_str).map(str::to_owned),
            character_file_id: character_files.get(&id).cloned(),
            id,
            id_only: true,
            ..CastMember::default()
        });
    }
    // Each `<namespace>.entities` map in the player-visible state: entity id to entity.
    for (key, value) in &state.state {
        if private.contains(key) || !key.ends_with(".entities") {
            continue;
        }
        let Some(entities) = value.as_object() else { continue };
        for (id, entity) in entities {
            if seen.contains(id) {
                continue;
            }
            let Some(entity) = entity.as_object() else { continue };
            seen.insert(id.clone());
            let text = |field: &str| entity.get(field).and_then(Json::as_str).map(str::to_owned);
            cast.members.push(CastMember {
                id: id.clone(),
                name: text("name"),
                kind_ids: ["created_form_id", "source"].iter().filter_map(|field| text(field)).collect(),
                ..CastMember::default()
            });
        }
    }
    // Player-known continuity entities: a record's source names its Setting file.
    for record in store.current_campaign_entities(campaign_id).unwrap_or_default() {
        if record.get("visibility").and_then(Json::as_str) != Some("player_known") {
            continue;
        }
        let Some(id) = record.get("record_id").and_then(Json::as_str) else { continue };
        let source_path = source_path(record.get("source_ref"));
        let name = record.get("name").and_then(Json::as_str).map(str::to_owned);
        if let Some(existing) = cast.members.iter_mut().find(|member| member.id == id && !member.id_only) {
            if existing.source_path.is_none() {
                existing.source_path = source_path;
            }
            continue;
        }
        if seen.insert(id.to_owned()) {
            cast.members.push(CastMember { id: id.to_owned(), name, source_path, ..CastMember::default() });
        }
    }
    for member in &mut cast.members {
        if let Some(RecordedPicture { art_id, character }) = imported.remove(&member.id) {
            (member.imported_art, member.character_id) = (Some(art_id), character);
        }
    }
    Ok(cast)
}

/// A source reference's Setting path: `{"path": …}` or the path itself.
fn source_path(source: Option<&Json>) -> Option<String> {
    let source = source?;
    let path = match source.as_str() {
        Some(path) => path,
        None => source.get("path")?.as_str()?,
    };
    let path = path.trim();
    (path.ends_with(".md") && !path.contains("..") && !path.starts_with('/')).then(|| path.to_owned())
}

/// The bundled Plan's starting entities and the Setting files they name
/// (`initial_state.entities[].source_ref`), read once per Plan. A Plan that isn't bundled has none.
fn plan_sources(bundled: &BundledPackages, plan_id: &str) -> Arc<BTreeMap<String, String>> {
    let cache = &bundled.portrait_cache.get::<PortraitCache>().plans;
    let mut plans = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(sources) = plans.get(plan_id) {
        return Arc::clone(sources);
    }
    let sources = Arc::new(read_plan_sources(&bundled.sources.campaign_plans_root, plan_id));
    plans.insert(plan_id.to_owned(), Arc::clone(&sources));
    sources
}

fn read_plan_sources(plans_root: &Path, plan_id: &str) -> BTreeMap<String, String> {
    let mut sources = BTreeMap::new();
    if !plain_id(plan_id) {
        return sources;
    }
    let Ok(text) = std::fs::read_to_string(plans_root.join(plan_id).join("plan.json")) else {
        return sources;
    };
    let Ok(plan) = serde_json::from_str::<Json>(&text) else { return sources };
    if plan.get("id").and_then(Json::as_str) != Some(plan_id) {
        return sources;
    }
    let Some(Json::Array(entities)) = plan.pointer("/initial_state/entities") else { return sources };
    for entity in entities {
        if let (Some(id), Some(path)) =
            (entity.get("id").and_then(Json::as_str), source_path(entity.get("source_ref")))
        {
            sources.insert(id.to_owned(), path);
        }
    }
    sources
}

/// One portrait image as a `data:` URL, or `None` when the art id is unknown or its file is
/// missing, too large, altered or not a WebP image (an imported one may also be PNG or JPEG). Reads
/// one file: call it off the store thread.
pub fn portrait_image(
    bundled: &BundledPackages,
    storage_root: Option<&Path>,
    art_id: &str,
) -> Option<String> {
    let Some(portrait) = bundled.portrait_catalogue().get(art_id) else {
        return imported_portrait(storage_root?, art_id);
    };
    let path = bundled.sources.portraits_root.join(&portrait.file);
    if std::fs::metadata(&path).ok()?.len() > IMAGE_BYTE_LIMIT {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    if bytes.len() as u64 > IMAGE_BYTE_LIMIT
        || bytes.len() < 12
        || &bytes[..4] != b"RIFF"
        || &bytes[8..12] != b"WEBP"
        || sha256_hex(&bytes) != portrait.sha256
    {
        return None;
    }
    Some(format!("data:image/webp;base64,{}", sylvia_base::b64::b64encode(&bytes)))
}

/// The catalogue and each Plan's starting sources, cached on [`BundledPackages`].
#[derive(Default)]
struct PortraitCache {
    catalogue: std::sync::OnceLock<PortraitCatalogue>,
    plans: std::sync::Mutex<BTreeMap<String, Arc<BTreeMap<String, String>>>>,
}

impl BundledPackages {
    /// The shipped portrait catalogue, read on first use.
    pub fn portrait_catalogue(&self) -> &PortraitCatalogue {
        self.portrait_cache
            .get::<PortraitCache>()
            .catalogue
            .get_or_init(|| PortraitCatalogue::read(&self.sources.portraits_root))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_ids_are_stripped_only_at_the_end() {
        assert_eq!(strip_count_suffix("goblin-2"), "goblin");
        assert_eq!(strip_count_suffix("giant_rat_12"), "giant_rat");
        assert_eq!(strip_count_suffix("goblin"), "goblin");
        assert_eq!(strip_count_suffix("12"), "12");
        assert_eq!(strip_count_suffix("rift-2b"), "rift-2b");
        assert_eq!(name_key("  Goblin 2 "), "goblin");
        assert_eq!(name_key("Goblin #3"), "goblin");
        assert_eq!(name_key("Room 101b"), "room 101b");
        assert_eq!(name_key("Asha Ren"), "asha ren");
    }

    #[test]
    fn only_plain_art_ids_name_files() {
        assert!(plain_id("severed-monster-rifthound"));
        assert!(plain_id("severed-inherited-guard_captain"));
        for bad in ["", "../x", "a/b", "A", "a--b", "a_-b", "-a", "a-", "_a", "a_", "a.webp", "a b"] {
            assert!(!plain_id(bad), "{bad}");
        }
    }

    #[test]
    fn source_paths_stay_inside_the_setting() {
        assert_eq!(
            source_path(Some(&serde_json::json!({"id": "x", "path": "content/monsters/rifthound.md"}))),
            Some("content/monsters/rifthound.md".to_owned())
        );
        assert_eq!(source_path(Some(&Json::from("../secret.md"))), None);
        assert_eq!(source_path(Some(&Json::from("/etc/x.md"))), None);
        assert_eq!(source_path(Some(&Json::from("npcs/x.json"))), None);
        assert_eq!(source_path(None), None);
    }
}
