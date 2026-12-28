//! `cargo xtask srd-lite creatures [--check]`: what each of the book's creatures can do beyond a
//! plain hit, read from the stat blocks the package carries (`content/corpus/monsters.json` and
//! `animals.json`) into the runtime's `creature_entries` definition, one line for each entry.
//!
//! The book writes its entries in a small set of sentences. A sentence this reads becomes data; one
//! it can't read is kept word for word in the entry's `not_built`, so nothing is dropped without
//! being named. An entry whose main effect wasn't read is not `usable`. An entry that needs no rule
//! ([`NO_RULE_NEEDED`]), or that another tool already carries out ([`ELSEWHERE`]), is listed under
//! that heading by name; every other entry is listed as not built.
//!
//! It also writes [`NOT_BUILT`], the list of what isn't built, by Challenge Rating and creature.
//! `--check` writes nothing and fails when the definition or the list would change, so a number that
//! differs from the book's fails it too.

use crate::util::{error, read_json, read_text, write, Result};
use regex::{Captures, Regex};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::LazyLock;

pub(super) const NOT_BUILT: &str = "docs/design/creature-entries-not-built.md";
const CORPUS: [&str; 2] = ["monsters.json", "animals.json"];

const SIZES: [&str; 6] = ["Tiny", "Small", "Medium", "Large", "Huge", "Gargantuan"];
const SIZE: &str = "(?:Tiny|Small|Medium|Large|Huge|Gargantuan)";
const CONDITION: &str = "(?:Blinded|Charmed|Deafened|Frightened|Grappled|Incapacitated|Paralyzed|\
                         Petrified|Poisoned|Prone|Restrained|Stunned|Unconscious)";
const ABILITY: &str = "(?:Strength|Dexterity|Constitution|Intelligence|Wisdom|Charisma)";
const DAMAGE: &str = "(?:Acid|Bludgeoning|Cold|Fire|Force|Lightning|Necrotic|Piercing|Poison|Psychic|\
                      Radiant|Slashing|Thunder)";
/// "14 (3d6 + 4)", or the flat "1".
const AMOUNT: &str = r"(?:\d+ \((\d+)d(\d+)(?: ([+−–]) (\d+))?\)|(\d+))";
/// The creature as its own text calls it: "wolf", "shambling mound".
const IT: &str = "[a-z][a-z’ -]*?";
/// Where a clause that closes with the creature's name may end, so that the whole name is read.
const END: &str = "(?P<end>$|[,;—]| and | plus )";

/// Traits a fight's rules don't read: how the creature breathes, climbs, squeezes through or is
/// found, what it knows, and where it comes back after its death.
const NO_RULE_NEEDED: &[&str] = &[
    "Amorphous",
    "Amphibious",
    "Beast of Burden",
    "Celestial Restoration",
    "Compression",
    "Demonic Restoration",
    "Diabolical Restoration",
    "Divine Awareness",
    "Eldritch Restoration",
    "Elemental Restoration",
    "Exalted Restoration",
    "Fiendish Restoration",
    "Hellish Restoration",
    "Hold Breath",
    "Iron Scent",
    "Jumper",
    "Limited Amphibiousness",
    "Mimicry",
    "Probing Telepathy",
    "Running Leap",
    "Shark Telepathy",
    "Speak with Beasts and Plants",
    "Spider Climb",
    "Standing Leap",
    "Telepathic Bond",
    "Training",
    "Treasure Sense",
    "Undead Restoration",
    "Vampiric Connection",
    "Water Breathing",
];

/// Entries the Game Master already records when preparing the creature: its attacks per action, its
/// spells, and the Dash, Disengage or Hide it takes as a Bonus Action.
const ELSEWHERE: &[&str] = &[
    "Cunning Action",
    "Deathless Agility",
    "Multiattack",
    "Nimble Escape",
    "Shadow Stealth",
    "Spellcasting",
];

#[derive(Serialize, Clone, Debug, PartialEq)]
struct Damage {
    /// "2d6", "d8", or "" for a flat amount, which is then the modifier.
    dice: String,
    /// The 2 and the 6 of "2d6", for rules that take them apart. None for a flat amount.
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    die: Option<String>,
    modifier: i64,
    #[serde(rename = "damage_type")]
    kind: String,
}

/// The thing that holds a creature until it is destroyed, such as a web.
#[derive(Serialize, Clone, Debug, PartialEq)]
struct Holding {
    name: String,
    armor_class: i64,
    hit_points: i64,
    vulnerabilities: Vec<String>,
    immunities: Vec<String>,
}

/// When a condition ends. With none of these set, something else has to remove it.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
struct Ends {
    #[serde(skip_serializing_if = "Option::is_none")]
    escape_dc: Option<i64>,
    /// It lasts as long as this other condition of the same entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    with: Option<String>,
    /// The `start` or `end` of the next turn of the `target` or the `source`.
    #[serde(skip_serializing_if = "Option::is_none")]
    turn: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    whose: Option<String>,
    /// The save is repeated at that turn; failing it brings the second failure.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    repeats_save: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    save_each_turn: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    rounds: Option<i64>,
    /// Damage ends it, and so does someone's action beside a sleeper.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    wakes: bool,
    /// The save that may end it when the target finishes a Long Rest.
    #[serde(skip_serializing_if = "Option::is_none")]
    long_rest_save: Option<Save>,
    #[serde(skip_serializing_if = "Option::is_none")]
    destroyed: Option<Holding>,
    /// It lasts while the creature concentrates on its song. Meanwhile the target is Incapacitated too, walks
    /// to the creature on its turns, and saves again when something else hurts it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    song: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
struct Condition {
    condition: String,
    ends: Ends,
    /// "one of two claws": what holds a grappled target.
    #[serde(skip_serializing_if = "Option::is_none")]
    holding_part: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    replaces: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
struct Moves {
    toward: bool,
    feet: i64,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
struct Outcome {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    damage: Vec<Damage>,
    /// Dealt in place of `damage` when the attacker is Bloodied, or the target with `bloodied_target`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    bloodied_damage: Vec<Damage>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    bloodied_target: bool,
    /// Dealt in place of `damage` when the target is Grappled by the attacker.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    held_damage: Vec<Damage>,
    /// Dealt besides `damage` when the attack roll had Advantage.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    advantage_damage: Vec<Damage>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    conditions: Vec<Condition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    moves: Option<Moves>,
    /// The Hit Point maximum falls by the damage taken: `all` of it, or one damage type's.
    #[serde(skip_serializing_if = "Option::is_none")]
    lowers_maximum: Option<String>,
}

impl Outcome {
    fn is_empty(&self) -> bool {
        *self == Outcome::default()
    }
}

/// What a target must be for an effect to touch it.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
struct Only {
    #[serde(skip_serializing_if = "Option::is_none")]
    max_size_rank: Option<usize>,
    /// The attacker moved this many feet straight toward the target just before the hit.
    #[serde(skip_serializing_if = "Option::is_none")]
    charged_feet: Option<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    types: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_types: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_species: Vec<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
struct Save {
    ability: String,
    dc: i64,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
struct Area {
    shape: String,
    feet: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    wide: Option<i64>,
    /// How far off a point the creature chooses may be.
    #[serde(skip_serializing_if = "Option::is_none")]
    within: Option<i64>,
}

/// Whom an entry can affect.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
struct Targets {
    /// One creature, not each.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    one: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    area: Option<Area>,
    #[serde(skip_serializing_if = "Option::is_none")]
    within: Option<i64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    seen: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    must_see_source: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    enemies: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    not_while_affected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    has_condition: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    held_by_source: bool,
    #[serde(flatten)]
    only: Only,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
struct Also {
    only: Only,
    outcome: Outcome,
}

/// One effect of an entry: on a hit, or by itself. Without a save, `always` happens.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
struct Effect {
    only: Only,
    #[serde(skip_serializing_if = "Option::is_none")]
    targets: Option<Targets>,
    #[serde(skip_serializing_if = "Option::is_none")]
    save: Option<Save>,
    #[serde(skip_serializing_if = "Outcome::is_empty")]
    always: Outcome,
    #[serde(skip_serializing_if = "Outcome::is_empty")]
    failure: Outcome,
    /// What a failed save does besides, to targets it fits.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    failure_also: Vec<Also>,
    #[serde(skip_serializing_if = "Outcome::is_empty")]
    second_failure: Outcome,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    half_on_success: bool,
    /// A target that saves can't be affected again for 24 hours.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    immune_after_success: bool,
}

impl Effect {
    fn does_something(&self) -> bool {
        !(self.always.is_empty()
            && self.failure.is_empty()
            && self.failure_also.is_empty()
            && self.second_failure.is_empty())
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
struct Attack {
    mode: String,
    to_hit: i64,
    reach: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    range: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    long_range: Option<i64>,
    /// Advantage against a target that is `hurt`, or `held` by the attacker.
    #[serde(skip_serializing_if = "Option::is_none")]
    advantage_if: Option<String>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
struct Entry {
    /// The whole of its main effect was read, so the rules can carry it out.
    usable: bool,
    cost: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    recharge: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    per_day: Option<i64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    recharges_on_rest: bool,
    /// It happens when the creature dies.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    on_death: bool,
    /// It happens by itself when another creature starts its turn near enough.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    at_turn_start: bool,
    /// Not while the creature is Incapacitated.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    while_able: bool,
    /// The creature concentrates on it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    concentration: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    returns_to_hand: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    attack: Option<Attack>,
    #[serde(skip_serializing_if = "Outcome::is_empty")]
    hit: Outcome,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    effects: Vec<Effect>,
    /// The book's own words for what wasn't read.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_built: Vec<String>,
}

/// One creature's stat block.
#[derive(Debug, Default)]
struct Creature {
    name: String,
    challenge_rating: String,
    condition_immunities: Vec<String>,
    pack_tactics: bool,
    entries: BTreeMap<String, Entry>,
    /// The names of what the rules can't carry out.
    not_built: Vec<String>,
    no_rule_needed: Vec<String>,
    elsewhere: Vec<String>,
}

impl Creature {
    /// The names of its usable entries that `fits` picks.
    fn named(&self, fits: impl Fn(&Entry) -> bool) -> Vec<&str> {
        let picked = self.entries.iter().filter(|(_, entry)| entry.usable && fits(entry));
        picked.map(|(name, _)| name.as_str()).collect()
    }

    /// Its attacks by how their names may be written: as the book prints them, without capitals, and
    /// with only the first letter one.
    fn spelled(&self) -> BTreeMap<String, &str> {
        let ways = |name: &str| {
            let small = name.to_lowercase();
            let sentence = format!("{}{}", &name[..1], &small[1..]);
            [name.to_owned(), small, sentence]
        };
        let attacks = self.named(|entry| entry.attack.is_some());
        attacks.into_iter().flat_map(|name| ways(name).map(|way| (way, name))).collect()
    }
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a pattern of this file")
}

fn number(text: &str) -> i64 {
    text.parse().expect("digits")
}

fn group(found: &Captures, index: usize) -> Option<String> {
    found.get(index).map(|part| part.as_str().to_owned())
}

/// The corpus file's pages as one text, without the footers, words broken at a line end joined.
fn book(text: &str) -> String {
    static FOOTER: LazyLock<Regex> =
        LazyLock::new(|| regex(r"\n?\s*(?:\d{3}\s+)?System\s+Reference\s+Document\s+5\.2\.1 *(?:\d{3})?\s*"));
    static WIDE: LazyLock<Regex> = LazyLock::new(|| regex(r"(foot)- ?\n(wide)"));
    static BROKEN: LazyLock<Regex> = LazyLock::new(|| regex(r"([a-z])- ?\n([a-z])"));
    let text = FOOTER.replace_all(text, "\n");
    let text = WIDE.replace_all(&text, "$1-$2");
    BROKEN.replace_all(&text, "$1$2").into_owned()
}

/// Each stat block's name and its text from the armor class on, on one line.
fn blocks(book: &str) -> Vec<(String, String)> {
    static START: LazyLock<Regex> =
        LazyLock::new(|| regex(&format!(r"\n([^\n]+)\n({SIZE}[^\n]*(?:\n[^\n]*)?)\nAC\s+\d+")));
    // The heading of the next group of creatures ("Black Dragons") stands at the end of this one.
    static HEADING: LazyLock<Regex> =
        LazyLock::new(|| regex(r"^[A-Z][A-Za-z’()-]*(?: [A-Z][A-Za-z’()-]*){0,4}$"));
    static CLOSED: LazyLock<Regex> = LazyLock::new(|| regex(r"[.)]$|, [A-Z][a-z]+$"));
    let starts: Vec<_> = START.captures_iter(book).collect();
    let mut read = Vec::new();
    for (index, start) in starts.iter().enumerate() {
        let from = start.get(0).expect("the match").start();
        let to = starts.get(index + 1).map_or(book.len(), |next| next.get(0).expect("the match").start());
        let mut lines: Vec<&str> =
            book[from..to].lines().map(str::trim).filter(|line| !line.is_empty()).collect();
        while lines.len() > 3
            && HEADING.is_match(lines[lines.len() - 1])
            && CLOSED.is_match(lines[lines.len() - 2])
        {
            lines.pop();
        }
        let body = lines[1..].join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
        read.push((start[1].trim().to_owned(), body.replace(" ,", ",").replace(" ;", ";")));
    }
    read
}

/// The named entries of a block's text after its Challenge Rating line: section, name, words.
fn entries(body: &str) -> Vec<(String, String, String)> {
    static SECTION: LazyLock<Regex> = LazyLock::new(|| {
        regex(r"([.)”a-z] )(Traits|Actions|Bonus Actions|Reactions|Legendary Actions) ([A-Z])")
    });
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        regex(
            r"^([A-Z][A-Za-z’'-]*(?:,? (?:of|the|and|or|in|to|with|from|for|a|[A-Z][A-Za-z’'-]*))*(?: \([^)]{1,70}\))?)\. [A-Z“]",
        )
    });
    static NOT_A_NAME: LazyLock<Regex> = LazyLock::new(|| {
        regex(&format!(
            r"^(?:Hit|Failure|Success|Trigger|Response|First|Second|Third|Melee|Ranged|DC|{SIZE}|{ABILITY} Saving)\b"
        ))
    });
    let body = format!(". {body} ");
    let mut sections: Vec<(String, usize, usize)> = Vec::new();
    let mut at = 0;
    while let Some(found) = SECTION.captures_at(&body, at) {
        let first = found.get(3).expect("the first letter").start();
        sections.push((found[2].to_owned(), found.get(2).expect("the section").start(), first));
        at = first;
    }
    let mut read = Vec::new();
    for (index, (section, _, from)) in sections.iter().enumerate() {
        let to = sections.get(index + 1).map_or(body.len(), |next| next.1);
        let text = body[*from..to].trim();
        // A name stands at the start, or after a sentence's end.
        let mut names: Vec<(usize, usize, String)> = Vec::new();
        let ends = text.match_indices(['.', '!', '”', ')']);
        let begins = std::iter::once(0).chain(ends.filter_map(|(at, mark)| {
            text[at + mark.len()..].starts_with(' ').then_some(at + mark.len() + 1)
        }));
        for begin in begins {
            if names.last().is_some_and(|(_, end, _)| begin < *end) {
                continue;
            }
            if let Some(found) = NAME.captures(&text[begin..]) {
                if !NOT_A_NAME.is_match(&found[1]) {
                    names.push((begin, begin + found[1].len() + 2, found[1].to_owned()));
                }
            }
        }
        for (index, (_, start, name)) in names.iter().enumerate() {
            let end = names.get(index + 1).map_or(text.len(), |next| next.0);
            read.push((section.clone(), name.clone(), text[*start..end].trim().to_owned()));
        }
    }
    read
}

/// `text` cut after each sentence.
fn sentences(text: &str) -> Vec<String> {
    static FEET: LazyLock<Regex> = LazyLock::new(|| regex(r"(\d) ft\. "));
    static BREAK: LazyLock<Regex> = LazyLock::new(|| regex(r"[.!]”? [A-Z“]"));
    let text = FEET.replace_all(text, "$1 ft ").into_owned();
    let mut read = Vec::new();
    let mut from = 0;
    while let Some(found) = BREAK.find_at(&text, from) {
        let next = found.as_str().rfind(' ').expect("the pattern has one") + found.start() + 1;
        read.push(text[from..next].trim().to_owned());
        from = next;
    }
    read.push(text[from..].trim().to_owned());
    read.retain(|sentence| !sentence.is_empty());
    read
}

#[derive(Clone, Copy)]
enum Clause {
    Damage,
    Plus,
    Bloodied,
    WhileHeld,
    WithAdvantage,
    Grapple,
    Held,
    Turn,
    Time,
    UntilHurt,
    RepeatOnce,
    Repeat,
    Instead,
    UntilDestroyed,
    Song,
    Lasting,
    Pushed,
    Moves,
    Maximum,
}

/// The clauses an outcome is made of, tried in order at its start.
static CLAUSES: LazyLock<Vec<(Clause, Regex)>> = LazyLock::new(|| {
    let has = r"(?:the target |it )?has the";
    let ending = "ending the effect on itself on a success";
    let c = CONDITION;
    [
        (Clause::Damage, format!(r"^(?:the target takes )?(?:an extra )?{AMOUNT} ({DAMAGE}) damage")),
        (Clause::WithAdvantage, format!(r"^,? plus {AMOUNT} ({DAMAGE}) damage if the attack roll had Advantage")),
        (Clause::Plus, format!(r"^[ —]plus {AMOUNT} ({DAMAGE}) damage")),
        (Clause::Bloodied, format!(r"^(?:, |—)or {AMOUNT} ({DAMAGE}) damage if (?:the )?({IT}) is Bloodied")),
        (
            Clause::WhileHeld,
            format!(r"^(?:, |—)or {AMOUNT} ({DAMAGE}) damage if the target is Grappled by the {IT}{END}"),
        ),
        (
            Clause::Grapple,
            format!(
                r"^{has} Grappled condition \(escape DC (\d+)\)(?: from ((?:one of |both |all )?(?:of the {IT}’s front |(?:two|three|four|six|eight|ten) )?[a-z]+))?"
            ),
        ),
        (Clause::Held, format!(r"^{has} ({c})(?: and ({c}))? conditions? until the grapple ends")),
        (
            Clause::Turn,
            format!(
                r"^{has} ({c})(?: and ({c}))? conditions? until the (start|end) of (its|the {IT}’s) next turn(, (?:at which point|when) it repeats the save)?"
            ),
        ),
        (Clause::Time, format!(r"^{has} ({c})(?: and ({c}))? conditions? for (\d+) (minute|hour)s?")),
        (Clause::UntilHurt, "^until it takes damage".to_owned()),
        (
            Clause::RepeatOnce,
            format!(
                r"^{has} ({c}) condition and repeats the save at the end of its next turn if it is still {c}, {ending}"
            ),
        ),
        (
            Clause::Repeat,
            format!(
                r"^{has} ({c}) condition,? and (?:it )?repeats the save at the end of each of its turns, {ending}"
            ),
        ),
        (Clause::Instead, format!(r"^the target has the ({c}) condition,? instead of the ({c}) condition(?:,? for (\d+) (minute|hour)s?)?")),
        (
            Clause::UntilDestroyed,
            format!(
                r"^{has} ({c}) condition until the ([a-z]+) is destroyed \(AC (\d+); HP (\d+); Vulnerability to ([A-Za-z, ]+) damage; Immunity to ([A-Za-z, ]+) damage\)"
            ),
        ),
        (
            Clause::Song,
            format!(
                r"^{has} ({c}) condition until the song ends and repeats the save at the end of each of its turns"
            ),
        ),
        (Clause::Lasting, format!(r"^{has} ({c}) condition")),
        (
            Clause::Pushed,
            format!(r"^the target is pushed (?:up to )?(\d+) feet straight away from the {IT}{END}"),
        ),
        (
            Clause::Moves,
            format!(
                r"^the {IT} (?:pushes|pulls|moves) the target (?:up to )?(\d+) feet straight (away from|toward) itself"
            ),
        ),
        (
            Clause::Maximum,
            format!(
                r"^(?:its|the target’s) Hit Point maximum decreases by an amount equal to the (?:({DAMAGE}) )?damage taken"
            ),
        ),
    ]
    .into_iter()
    .map(|(clause, pattern)| (clause, regex(&pattern)))
    .collect()
});

/// Whether a clause may end where `rest` begins.
fn ends_here(rest: &str) -> bool {
    rest.is_empty()
        || rest.starts_with([',', ';', '—'])
        || rest.starts_with(" and ")
        || rest.starts_with(" plus ")
}

fn damage(found: &Captures) -> Damage {
    let kind = found[6].to_lowercase();
    if let Some(flat) = group(found, 5) {
        return Damage { dice: String::new(), count: None, die: None, modifier: number(&flat), kind };
    }
    let (count, die) = (number(&found[1]), found[2].to_owned());
    let dice = if count == 1 { format!("d{die}") } else { format!("{count}d{die}") };
    let sign = if group(found, 3).is_some_and(|sign| sign != "+") { -1 } else { 1 };
    let modifier = sign * group(found, 4).map_or(0, |modifier| number(&modifier));
    Damage { dice, count: Some(count), die: Some(die), modifier, kind }
}

/// The data in an outcome's words, and the words from the first clause this can't read.
fn outcome(text: &str) -> (Outcome, String) {
    static JOIN: LazyLock<Regex> = LazyLock::new(|| regex(r"^(?:, and |; and |, | and )"));
    let mut read = Outcome::default();
    let mut rest = text;
    while !rest.is_empty() {
        let first = rest.len() == text.len();
        let body = if first { rest } else { &rest[JOIN.find(rest).map_or(0, |join| join.end())..] };
        let matched = CLAUSES.iter().find_map(|(clause, pattern)| {
            let from = match clause {
                Clause::Plus | Clause::Bloodied | Clause::WhileHeld | Clause::WithAdvantage => rest,
                _ => body,
            };
            let found = pattern.captures(from)?;
            let after = &from[found.name("end").map_or(found[0].len(), |end| end.start())..];
            ends_here(after).then_some((*clause, found, after))
        });
        let Some((clause, found, after)) = matched else { return (read, body.to_owned()) };
        let named: Vec<String> =
            [1, 2].iter().filter_map(|index| group(&found, *index)).map(|name| name.to_lowercase()).collect();
        let plain =
            |condition: String, ends: Ends| Condition { condition, ends, holding_part: None, replaces: None };
        match clause {
            Clause::Damage | Clause::Plus => read.damage.push(damage(&found)),
            Clause::Bloodied => {
                read.bloodied_damage.push(damage(&found));
                read.bloodied_target = &found[7] == "target";
            }
            Clause::WhileHeld => read.held_damage.push(damage(&found)),
            Clause::WithAdvantage => read.advantage_damage.push(damage(&found)),
            Clause::Grapple => read.conditions.push(Condition {
                condition: "grappled".into(),
                ends: Ends { escape_dc: Some(number(&found[1])), ..Ends::default() },
                holding_part: group(&found, 2),
                replaces: None,
            }),
            Clause::Held => read.conditions.extend(
                named
                    .into_iter()
                    .map(|name| plain(name, Ends { with: Some("grappled".into()), ..Ends::default() })),
            ),
            Clause::Turn => {
                let ends = Ends {
                    turn: group(&found, 3),
                    whose: Some(if &found[4] == "its" { "target" } else { "source" }.into()),
                    repeats_save: found.get(5).is_some(),
                    ..Ends::default()
                };
                read.conditions.extend(named.into_iter().map(|name| plain(name, ends.clone())));
            }
            Clause::Time => {
                let ends = Ends { rounds: rounds(&found, 3), ..Ends::default() };
                read.conditions.extend(named.into_iter().map(|name| plain(name, ends.clone())));
            }
            Clause::UntilHurt => match read.conditions.last_mut() {
                Some(last) => last.ends.wakes = true,
                None => return (read, body.to_owned()),
            },
            Clause::RepeatOnce => read.conditions.push(plain(named[0].clone(), once_more())),
            Clause::Repeat => read
                .conditions
                .push(plain(named[0].clone(), Ends { save_each_turn: true, ..Ends::default() })),
            Clause::Instead => read.conditions.push(Condition {
                replaces: Some(named[1].clone()),
                ..plain(named[0].clone(), Ends { rounds: rounds(&found, 3), ..Ends::default() })
            }),
            Clause::UntilDestroyed => {
                let holding = Holding {
                    name: found[2].to_owned(),
                    armor_class: number(&found[3]),
                    hit_points: number(&found[4]),
                    vulnerabilities: damage_types(&found[5]),
                    immunities: damage_types(&found[6]),
                };
                let ends = Ends { destroyed: Some(holding), ..Ends::default() };
                read.conditions.push(plain(named[0].clone(), ends));
            }
            Clause::Song => read
                .conditions
                .push(plain(named[0].clone(), Ends { save_each_turn: true, song: true, ..Ends::default() })),
            Clause::Lasting => read.conditions.push(plain(named[0].clone(), Ends::default())),
            Clause::Pushed => read.moves = Some(Moves { toward: false, feet: number(&found[1]) }),
            Clause::Moves => {
                read.moves = Some(Moves { toward: &found[2] != "away from", feet: number(&found[1]) });
            }
            Clause::Maximum => {
                read.lowers_maximum = Some(group(&found, 1).unwrap_or_else(|| "all".into()).to_lowercase());
            }
        }
        rest = after;
    }
    (read, String::new())
}

/// The rounds in "10 minutes" or "24 hours", whose number is group `at`.
fn rounds(found: &Captures, at: usize) -> Option<i64> {
    let count = number(found.get(at)?.as_str());
    Some(count * if &found[at + 1] == "minute" { 10 } else { 600 })
}

/// The damage types in "Bludgeoning, Poison, and Psychic".
fn damage_types(list: &str) -> Vec<String> {
    static BETWEEN: LazyLock<Regex> = LazyLock::new(|| regex(r", and |, | and "));
    BETWEEN.split(list).map(str::to_lowercase).collect()
}

/// Until the end of the target's next turn, when it repeats the save.
fn once_more() -> Ends {
    Ends { turn: Some("end".into()), whose: Some("target".into()), repeats_save: true, ..Ends::default() }
}

fn size_rank(name: &str) -> usize {
    SIZES.iter().position(|size| *size == name).expect("a size of the pattern")
}

/// Whom "each creature in a 15-foot Cone" or "one creature within 5 feet" names.
fn targets(text: &str) -> Option<Targets> {
    static WHO: LazyLock<Regex> = LazyLock::new(|| {
        regex(&format!(
            r"^(each|one) (?:({SIZE}) or smaller )?(creature|enemy|Humanoid and Giant|Humanoid|Beast or Humanoid)( that isn’t currently affected by this breath)? (.*)$"
        ))
    });
    static SEES: LazyLock<Regex> =
        LazyLock::new(|| regex(&format!(r" that can see the {IT}( and isn’t an Undead)?$")));
    static AREAS: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
        [
            ("cone", r"in an? (\d+)-foot Cone".to_owned()),
            ("line", r"in an? (\d+)-foot-long, (\d+)-foot-wide Line".to_owned()),
            ("emanation", format!(r"in an? (\d+)-foot Emanation originating from the {IT}")),
            ("sphere", r"in an? (\d+)-foot-radius Sphere centered on that point".to_owned()),
            (
                "far_sphere",
                format!(r"in an? (\d+)-foot-radius Sphere centered on a point (?:the {IT} can see )?within (\d+) feet"),
            ),
            ("own_space", format!(r"in the {IT}’s space")),
        ]
        .into_iter()
        .map(|(shape, pattern)| (shape, regex(&format!("^{pattern}$"))))
        .collect()
    });
    static NEAR: LazyLock<Regex> = LazyLock::new(|| {
        regex(&format!(
            r"^(the {IT} can see )?within (\d+) feet(?: of itself)?((?: that)? the {IT} can see)?( that has the Prone condition)?$"
        ))
    });
    static HELD: LazyLock<Regex> = LazyLock::new(|| regex(&format!(r"^Grappled by the {IT}$")));
    let who = WHO.captures(text)?;
    let mut read = Targets { one: &who[1] == "one", ..Targets::default() };
    read.only.max_size_rank = group(&who, 2).map(|size| size_rank(&size));
    read.enemies = &who[3] == "enemy";
    if who[3].starts_with("Beast") {
        read.only.types.push("beast".into());
    }
    if who[3].ends_with("Humanoid") {
        read.only.types.push("humanoid".into());
    }
    if &who[3] == "Humanoid and Giant" {
        read.only.types.extend(["humanoid".into(), "giant".into()]);
    }
    read.not_while_affected = who.get(4).is_some();
    let mut rest = who[5].to_owned();
    if let Some(sees) = SEES.captures(&rest.clone()) {
        read.must_see_source = true;
        if sees.get(1).is_some() {
            read.only.not_types.push("undead".into());
        }
        rest.truncate(sees.get(0).expect("the match").start());
    }
    for (shape, pattern) in AREAS.iter() {
        let Some(found) = pattern.captures(&rest) else { continue };
        let second = group(&found, 2).map(|feet| number(&feet));
        let far = *shape == "far_sphere";
        read.area = Some(Area {
            shape: if far { "sphere" } else { shape }.into(),
            feet: group(&found, 1).map_or(0, |feet| number(&feet)),
            wide: second.filter(|_| !far),
            within: second.filter(|_| far),
        });
        return Some(read);
    }
    if HELD.is_match(&rest) {
        read.has_condition = Some("grappled".into());
        read.held_by_source = true;
        return Some(read);
    }
    let near = NEAR.captures(&rest)?;
    read.within = Some(number(&near[2]));
    read.seen = near.get(1).is_some() || near.get(3).is_some();
    read.has_condition = near.get(4).map(|_| "prone".into());
    Some(read)
}

/// The words an effect was read from without its condition, or with it when nothing of it was read.
fn unread(sentence: &str, read: &Outcome, left: String) -> String {
    match read.is_empty() {
        true => sentence.trim_end_matches('.').to_owned(),
        false => left,
    }
}

/// Where the latest outcome was put, for a sentence that adds to it.
#[derive(Clone, Copy)]
enum Latest {
    Nothing,
    Hit,
    Always,
    Failure,
    SecondFailure,
}

struct EntryReader {
    entry: Entry,
    /// What a hit target must be for the save the next sentence describes.
    needs: Only,
    /// Whether the current effect's save was read.
    saving: bool,
    latest: Latest,
    /// Whether the next save is for the end of a Long Rest.
    resting: bool,
    /// How far off "that point" of the next save may be.
    aims_within: Option<i64>,
    main_effect_lost: bool,
}

impl EntryReader {
    fn latest(&mut self) -> Option<&mut Outcome> {
        let effect = self.entry.effects.last_mut();
        match self.latest {
            Latest::Nothing => None,
            Latest::Hit => Some(&mut self.entry.hit),
            Latest::Always => effect.map(|effect| &mut effect.always),
            Latest::Failure => effect.map(|effect| &mut effect.failure),
            Latest::SecondFailure => effect.map(|effect| &mut effect.second_failure),
        }
    }

    /// The latest outcome that grapples the target, for what lasts as long as the grapple.
    fn grappling(&mut self) -> Option<&mut Outcome> {
        fn grapples(read: &Outcome) -> bool {
            read.conditions.iter().any(|held| held.condition == "grappled")
        }
        let also = self.entry.effects.last().and_then(|effect| effect.failure_also.last());
        if also.is_some_and(|also| grapples(&also.outcome)) {
            return self.entry.effects.last_mut()?.failure_also.last_mut().map(|also| &mut also.outcome);
        }
        self.latest().filter(|read| grapples(read))
    }

    fn drop_words(&mut self, words: impl Into<String>) {
        self.entry.not_built.push(words.into());
    }

    /// Read `sentence` into the entry, or keep its words.
    fn sentence(&mut self, sentence: &str) {
        static ATTACK: LazyLock<Regex> = LazyLock::new(|| {
            regex(&format!(
                r"^(Melee or Ranged|Melee|Ranged) Attack Roll: \+ ?(\d+)(?: \(with Advantage if the target (doesn’t have all its Hit Points|is Grappled by the {IT})\))?, (?:reach (\d+) (?:ft|feet)\.?)?(?: or )?(?:range (\d+)(?:/(\d+))? (?:ft|feet\.))? ?"
            ))
        });
        let mut sentence = sentence;
        if let Some(found) = ATTACK.captures(sentence) {
            let range = group(&found, 5).map(|feet| number(&feet));
            self.entry.attack = Some(Attack {
                mode: match &found[1] {
                    "Melee" => "melee",
                    "Ranged" => "ranged",
                    _ => "either",
                }
                .into(),
                to_hit: number(&found[2]),
                reach: group(&found, 4).map_or(5, |feet| number(&feet)),
                range,
                long_range: group(&found, 6).map(|feet| number(&feet)).or(range),
                advantage_if: group(&found, 3)
                    .map(|when| if when.starts_with("doesn’t") { "hurt" } else { "held" }.into()),
            });
            sentence = &sentence[found[0].len()..];
            if sentence.is_empty() {
                return;
            }
        }
        let body = sentence.strip_suffix('.').unwrap_or(sentence);
        let read =
            self.hit(body) || self.rider(body) || self.save(body) || self.result(body) || self.addition(body);
        if !read {
            self.drop_words(sentence);
        }
    }

    /// "Hit: 5 (1d6 + 2) Piercing damage", and whom the save after it is for.
    fn hit(&mut self, body: &str) -> bool {
        let Some(words) = body.strip_prefix("Hit: ") else { return false };
        if self.entry.attack.is_none() {
            return false;
        }
        let words = words.strip_prefix("The target ").unwrap_or(words);
        let words =
            words.strip_suffix(", and the target is subjected to the following effect").unwrap_or(words);
        let (read, left) = outcome(words);
        self.entry.hit = read;
        self.latest = Latest::Hit;
        if !left.is_empty() {
            self.drop_words(left);
        }
        true
    }

    /// "If the target is a Medium or smaller creature, it has the Prone condition".
    fn rider(&mut self, body: &str) -> bool {
        static SIZED: LazyLock<Regex> = LazyLock::new(|| {
            regex(&format!(
                r"^If (?:the )?target is (?:an? )?({SIZE}) or smaller(?: creature)?(?: and the {IT} moved (\d+)\+ feet straight toward it immediately before the hit)?, (.*)$"
            ))
        });
        static KIND: LazyLock<Regex> = LazyLock::new(|| {
            regex(
                r"^If the target is a (creature that isn’t an Undead or elf|non-Undead creature|creature|Humanoid), (.*)$",
            )
        });
        let attacks = self.entry.attack.is_some();
        let (only, words) = if let Some(found) = SIZED.captures(body) {
            let only = Only {
                max_size_rank: Some(size_rank(&found[1])),
                charged_feet: group(&found, 2).map(|feet| number(&feet)),
                ..Only::default()
            };
            (only, found[3].to_owned())
        } else if let Some(found) = KIND.captures(body).filter(|_| attacks) {
            let mut only = Only::default();
            match &found[1] {
                "creature that isn’t an Undead or elf" => {
                    only.not_types.push("undead".into());
                    only.not_species.push("elf".into());
                }
                "non-Undead creature" => only.not_types.push("undead".into()),
                "Humanoid" => only.types.push("humanoid".into()),
                _ => {}
            }
            let words = found[2].to_owned();
            if words == "it is subjected to the following effect"
                || words == "it must make the following saving throw"
            {
                self.needs = only;
                return true;
            }
            (only, words)
        } else {
            return false;
        };
        let (read, left) = outcome(&words);
        if !left.is_empty() {
            self.drop_words(unread(body, &read, left));
        }
        if read.is_empty() {
            return true;
        }
        if attacks {
            self.entry.effects.push(Effect { only, always: read, ..Effect::default() });
            self.latest = Latest::Always;
        } else if let Some(effect) = self.entry.effects.last_mut().filter(|_| self.saving) {
            effect.failure_also.push(Also { only, outcome: read });
        } else {
            self.drop_words(body);
        }
        true
    }

    /// "Dexterity Saving Throw: DC 12, each creature in a 15-foot Cone".
    fn save(&mut self, body: &str) -> bool {
        static SAVE: LazyLock<Regex> =
            LazyLock::new(|| regex(&format!(r"^({ABILITY}) Saving Throw: DC (\d+)(?:, (.*))?$")));
        let Some(found) = SAVE.captures(body) else { return false };
        if std::mem::take(&mut self.resting) {
            let save = Save { ability: found[1].to_lowercase(), dc: number(&found[2]) };
            self.saving = false;
            if let Some(last) = self.latest().and_then(|latest| latest.conditions.last_mut()) {
                last.ends.long_rest_save = Some(save);
                return true;
            }
            return false;
        }
        let mut whom = group(&found, 3).map(|words| targets(&words));
        if let Some(area) = whom.iter_mut().flatten().find_map(|read| read.area.as_mut()) {
            area.within = area.within.or(self.aims_within.take());
        }
        let known = match &whom {
            Some(read) => read.is_some(),
            None => self.entry.attack.is_some(),
        };
        self.saving = known;
        if !known {
            self.main_effect_lost = true;
            return false;
        }
        self.entry.effects.push(Effect {
            only: std::mem::take(&mut self.needs),
            targets: whom.flatten(),
            save: Some(Save { ability: found[1].to_lowercase(), dc: number(&found[2]) }),
            ..Effect::default()
        });
        self.latest = Latest::Nothing;
        true
    }

    /// "Failure: 17 (5d6) Fire damage" and the lines like it.
    fn result(&mut self, body: &str) -> bool {
        static RESULT: LazyLock<Regex> =
            LazyLock::new(|| regex(r"^(First Failure|Second Failure|Failure|Success): (.*)$"));
        static IMMUNE: LazyLock<Regex> = LazyLock::new(|| {
            regex(&format!(r"^The target is immune to this {IT}’s [A-Za-z’ -]+ for (?:the next )?24 hours$"))
        });
        let Some(found) = RESULT.captures(body) else { return false };
        let words = match found[2].strip_prefix("The target") {
            Some(rest) => format!("the target{rest}"),
            None => found[2].to_owned(),
        };
        let first = &found[1] != "Second Failure";
        if &found[1] != "Success" && first && !self.saving {
            self.main_effect_lost = true;
        }
        let Some(effect) = self.entry.effects.last_mut().filter(|_| self.saving) else { return false };
        if &found[1] == "Success" {
            effect.half_on_success |= matches!(&found[2], "Half damage" | "Half damage only");
            effect.immune_after_success |= IMMUNE.is_match(&found[2]);
            return matches!(&found[2], "Half damage" | "Half damage only") || IMMUNE.is_match(&found[2]);
        }
        let (read, left) = outcome(&words);
        if read.is_empty() {
            self.main_effect_lost |= first;
        } else if first {
            effect.failure = read.clone();
            self.latest = Latest::Failure;
        } else {
            effect.second_failure = read.clone();
            self.latest = Latest::SecondFailure;
        }
        if !left.is_empty() {
            self.drop_words(unread(body, &read, left));
        }
        true
    }

    /// A sentence that adds to the outcome before it, or to the entry.
    fn addition(&mut self, body: &str) -> bool {
        static AIMS: LazyLock<Regex> = LazyLock::new(|| {
            regex(&format!(r"^The {IT} hurls an? [a-z]+ at a point it can see within (\d+) feet$"))
        });
        static EXPLODES: LazyLock<Regex> =
            LazyLock::new(|| regex(&format!("^The {IT} explodes when it dies$")));
        static RETURNS: LazyLock<Regex> = LazyLock::new(|| {
            regex("^Hit or Miss: The spear magically returns to the [a-z]+’s hand immediately after a ranged attack$")
        });
        static WHILE: LazyLock<Regex> = LazyLock::new(|| {
            regex(&format!(
                r"^While ({CONDITION}), the target (?:also )?has the ({CONDITION}) condition(?: and (can’t be targeted by the {IT}’s Tail))?$"
            ))
        });
        static GRAPPLED: LazyLock<Regex> = LazyLock::new(|| {
            regex(&format!(
                r"^Until the grapple ends, the target has the ({CONDITION})(?: and ({CONDITION}))? conditions?(?:(?:, and|,| and) (.*))?$"
            ))
        });
        const EACH_TURN: [&str; 3] = [
            "The target repeats the save at the end of each of its turns, ending the effect on itself on a success",
            "It repeats the save at the end of each of its turns, ending the effect on itself on a success",
            "At the end of each of its turns, the target repeats the save, ending the effect on itself on a success",
        ];
        const AND_EACH_TURN: &str = ", and it repeats the save at the end of each of its turns, ending the effect on itself on a success";
        const AND_EACH_DAY: &str =
            ", and it repeats the save every 24 hours that elapse, ending the effect on itself on a success";
        const AFTER_REST: &str =
            "Whenever the Poisoned target finishes a Long Rest, it is subjected to the following effect";
        const ONCE: &str = "The target repeats the save at the end of its next turn if it is still Restrained, ending the effect on itself on a success";
        const WAKES: &str = "This effect ends for the target if it takes damage or a creature within 5 feet of it takes an action to wake it";
        if let Some(found) = AIMS.captures(body) {
            self.aims_within = Some(number(&found[1]));
            return true;
        }
        if EXPLODES.is_match(body) {
            self.entry.on_death = true;
            return true;
        }
        if RETURNS.is_match(body) {
            self.entry.returns_to_hand = true;
            return true;
        }
        // Each of an entry's uses does something else: the rules don't know which one is due.
        if body.contains(" has a different effect") {
            self.main_effect_lost = true;
            return false;
        }
        if let Some(found) = GRAPPLED.captures(body) {
            let Some(holding) = self.grappling() else { return false };
            let named = [1, 2].iter().filter_map(|index| group(&found, *index));
            holding.conditions.extend(named.map(|name| Condition {
                condition: name.to_lowercase(),
                ends: Ends { with: Some("grappled".into()), ..Ends::default() },
                holding_part: None,
                replaces: None,
            }));
            if let Some(rest) = group(&found, 3) {
                self.drop_words(format!("Until the grapple ends, the target {rest}."));
            }
            return true;
        }
        let save = self.entry.effects.last().and_then(|effect| effect.save.clone());
        let Some(latest) = self.latest() else { return false };
        if let Some(words) = body.strip_prefix("The target ").filter(|words| words.starts_with("has the ")) {
            let (read, left) = outcome(words);
            let only_conditions = Outcome { conditions: read.conditions.clone(), ..Outcome::default() };
            if left.is_empty() && read == only_conditions {
                latest.conditions.extend(read.conditions);
                return true;
            }
        }
        let Some(last) = latest.conditions.last_mut() else { return false };
        if let Some(words) = body.strip_suffix(AND_EACH_TURN) {
            last.ends = Ends { save_each_turn: true, ..Ends::default() };
            self.drop_words(words);
        } else if let Some(words) = body.strip_suffix(AND_EACH_DAY).filter(|_| save.is_some()) {
            last.ends.long_rest_save = save;
            self.drop_words(words);
        } else if body == AFTER_REST && last.condition == "poisoned" {
            self.resting = true;
        } else if body == "Success: The Poisoned condition ends" && last.ends.long_rest_save.is_some() {
            // The save after a Long Rest already ends it.
        } else if EACH_TURN.contains(&body) {
            last.ends = Ends { save_each_turn: true, ..Ends::default() };
        } else if body == ONCE {
            last.ends = once_more();
        } else if body == "After 1 minute, it succeeds automatically" {
            last.ends.rounds = Some(10);
        } else if body == WAKES {
            last.ends.wakes = true;
        } else if let Some(found) = WHILE
            .captures(body)
            .filter(|found| latest.conditions.iter().any(|c| c.condition == found[1].to_lowercase()))
        {
            latest.conditions.push(Condition {
                condition: found[2].to_lowercase(),
                ends: Ends { with: Some(found[1].to_lowercase()), ..Ends::default() },
                holding_part: None,
                replaces: None,
            });
            if let Some(tail) = group(&found, 3) {
                self.drop_words(tail);
            }
        } else {
            return false;
        }
        true
    }
}

/// `text` with "any creature that starts its turn near this" as each creature in an emanation, whether it said
/// so, and whether that is only while the creature can act.
fn turn_start(text: &str) -> (String, bool, bool) {
    static AURA: LazyLock<Regex> = LazyLock::new(|| {
        regex(&format!(
            r"^The ({IT}) emanates an aura in a (\d+)- ?foot Emanation while it doesn’t have the Incapacitated condition\. (.*)any enemy that starts its turn in the aura"
        ))
    });
    static STARTS: LazyLock<Regex> = LazyLock::new(|| {
        regex(&format!(
            r"any (creature|Beast or Humanoid) that starts its turn (?:in a|within) (\d+)(?:-foot Emanation originating from| feet of) the ([a-z]+(?: [a-z]+)?)(?:( and can see the {IT}’s true form)|\.)"
        ))
    });
    if let Some(found) = AURA.captures(text) {
        let whom = format!(
            "{}each enemy in a {}-foot Emanation originating from the {}",
            &found[3], &found[2], &found[1]
        );
        return (text.replacen(&found[0], &whom, 1), true, true);
    }
    let Some(found) = STARTS.captures(text) else { return (text.to_owned(), false, false) };
    let sees =
        if found.get(4).is_some() { format!(" that can see the {}", &found[3]) } else { ".".to_owned() };
    let whom = format!(
        "each {} in a {}-foot Emanation originating from the {}{sees}",
        &found[1], &found[2], &found[3]
    );
    (text.replacen(&found[0], &whom, 1), true, false)
}

/// `text` without what every song of this kind does: it lasts while the creature concentrates on it, and
/// whoever it holds is Incapacitated and walks to the creature. `None` when it isn't such a song.
fn song(text: &str) -> Option<String> {
    static SONG: LazyLock<Regex> = LazyLock::new(|| {
        regex(&format!(
            r"^The {IT} sings a magical melody, which lasts until the {IT}’s Concentration ends on it\. (.*?) when the song starts\. (Failure: [^.]*\.) While Charmed, the target has the Incapacitated condition and ignores the [A-Z][A-Za-z ]+ of other [a-z]+\. If the target is more than 5 feet from the {IT}, the target moves on its turn toward the {IT} by the most direct route, trying to get within 5 feet of the {IT}\. It doesn’t avoid Opportunity Attacks; however, before moving into damaging terrain \(such as lava or a pit\) and whenever it takes damage from a source other than the {IT}, the target repeats the save\. "
        ))
    });
    let found = SONG.captures(text)?;
    Some(text.replacen(&found[0], &format!("{}. {} ", &found[1], &found[2]), 1))
}

/// One entry's data, or `None` for one that is neither an attack nor a save.
fn read_entry(section: &str, name: &str, text: &str) -> Option<Entry> {
    static USES: LazyLock<Regex> =
        LazyLock::new(|| regex(r"^(?:Recharge (\d)(?:–6)?|(\d+)/Day|(Recharge after .*))$"));
    static CURSED: LazyLock<Regex> = LazyLock::new(|| {
        regex(&format!(
            r"the target is cursed for (\d+ (?:minute|hour)s?)\. Until the curse ends, the target has the ({CONDITION} and {CONDITION}) conditions\."
        ))
    });
    if section == "Legendary Actions" || !(text.contains("Attack Roll:") || text.contains("Saving Throw: DC"))
    {
        return None;
    }
    let note = name.split_once(" (").and_then(|(_, note)| note.strip_suffix(')'));
    let cost = match section {
        "Actions" => "action",
        "Bonus Actions" => "bonus_action",
        "Reactions" => "reaction",
        _ => "none",
    };
    let mut reader = EntryReader {
        entry: Entry { cost: cost.into(), ..Entry::default() },
        needs: Only::default(),
        saving: false,
        latest: Latest::Nothing,
        resting: false,
        aims_within: None,
        main_effect_lost: false,
    };
    if let Some(note) = note {
        match USES.captures(note) {
            Some(uses) => {
                reader.entry.recharge = group(&uses, 1).map(|from| number(&from));
                reader.entry.per_day = group(&uses, 2).map(|uses| number(&uses));
                reader.entry.recharges_on_rest = uses.get(3).is_some();
            }
            None => reader.drop_words(format!("({note})")),
        }
    }
    // Whoever starts a turn near the creature is each creature in an area around it, at that moment.
    let (text, at_turn_start, while_able) = turn_start(text);
    (reader.entry.at_turn_start, reader.entry.while_able) = (at_turn_start, while_able);
    let sung = song(&text);
    reader.entry.concentration = sung.is_some();
    reader.main_effect_lost = sung.is_none() && text.contains("until the song ends");
    let text = sung.unwrap_or(text);
    // A curse that is two conditions for a time is read as those; what else ends a curse is left out.
    let text = CURSED.replace(&text, "the target has the $2 conditions for $1.");
    if matches!(text, Cow::Owned(_)) {
        reader.drop_words("the target is cursed");
    }
    for sentence in sentences(&text) {
        reader.sentence(&sentence);
    }
    let mut entry = reader.entry;
    if entry.concentration {
        // Whom one of these songs holds doesn't hear another.
        for whom in entry.effects.iter_mut().filter_map(|effect| effect.targets.as_mut()) {
            whom.not_while_affected = true;
        }
    }
    entry.usable = match entry.attack {
        Some(_) => !entry.hit.is_empty(),
        None => !entry.effects.is_empty() && !reader.main_effect_lost,
    };
    // A save after a hit that would bring nothing the rules carry out isn't rolled.
    if entry.attack.is_some() {
        let (kept, lost): (Vec<_>, Vec<_>) = entry.effects.into_iter().partition(Effect::does_something);
        entry.effects = kept;
        for save in lost.into_iter().filter_map(|effect| effect.save) {
            let ability = format!("{}{}", save.ability[..1].to_uppercase(), &save.ability[1..]);
            entry.not_built.push(format!("{ability} Saving Throw: DC {}.", save.dc));
        }
    }
    Some(entry)
}

fn read_creature(name: &str, body: &str) -> Result<Creature> {
    static RATING: LazyLock<Regex> = LazyLock::new(|| regex(r"CR (\d+(?:/\d+)?)[^)]*\)"));
    static IMMUNITIES: LazyLock<Regex> = LazyLock::new(|| regex(r" Immunities (.*?) (?:Gear|Senses) "));
    static ANY: LazyLock<Regex> = LazyLock::new(|| regex(&format!("{CONDITION}|Exhaustion")));
    let rating = RATING.captures(body).ok_or_else(|| error(format!("{name}: no Challenge Rating")))?;
    let rated = rating.get(0).expect("the match");
    let mut creature =
        Creature { name: name.to_owned(), challenge_rating: rating[1].to_owned(), ..Creature::default() };
    if let Some(immune) = IMMUNITIES.captures(&body[..rated.start()]) {
        let named: BTreeSet<String> = ANY.find_iter(&immune[1]).map(|c| c.as_str().to_lowercase()).collect();
        creature.condition_immunities = named.into_iter().collect();
    }
    for (section, entry_name, text) in entries(body[rated.end()..].trim()) {
        let plain = entry_name.split(" (").next().unwrap_or_default().to_owned();
        if ELSEWHERE.contains(&plain.as_str()) {
            creature.elsewhere.push(plain);
        } else if let Some(entry) = read_entry(&section, &entry_name, &text) {
            // A stat block can name two of its entries alike in two sections.
            let mut key = plain.clone();
            if creature.entries.contains_key(&key) {
                key = format!("{plain} ({section})");
            }
            if !entry.usable {
                creature.not_built.push(key.clone());
            }
            creature.entries.insert(key, entry);
        } else if plain == "Pack Tactics" {
            creature.pack_tactics = true;
        } else if NO_RULE_NEEDED.contains(&plain.as_str()) {
            creature.no_rule_needed.push(plain);
        } else {
            let legendary = if section == "Legendary Actions" { " (Legendary Action)" } else { "" };
            creature.not_built.push(format!("{plain}{legendary}"));
        }
    }
    Ok(creature)
}

fn read_creatures(root: &Path) -> Result<BTreeMap<String, Creature>> {
    let mut read = BTreeMap::new();
    for file in CORPUS {
        let path = root.join("rulesets/srd-lite/content/corpus").join(file);
        let corpus = read_json(&path)?;
        let pages = corpus["page_records"].as_array().ok_or_else(|| error(format!("{file}: no pages")))?;
        let text: String =
            pages.iter().flat_map(|page| [page["text"].as_str().unwrap_or_default(), "\n"]).collect();
        for (name, body) in blocks(&book(&text)) {
            if read.insert(name.clone(), read_creature(&name, &body)?).is_some() {
                return Err(error(format!("two stat blocks are named {name}")));
            }
        }
    }
    Ok(read)
}

/// `value` on one line of ASCII JSON, which is also YAML.
fn line(value: &impl Serialize) -> Result<String> {
    let value = serde_json::to_value(value).map_err(|problem| error(problem.to_string()))?;
    Ok(sylvia_base::json::dumps(&value, sylvia_base::json::Dump::DEFAULT))
}

/// The runtime's `creature_entries` definition.
fn definition(creatures: &BTreeMap<String, Creature>) -> Result<String> {
    let mut text = format!("{DEFINITION}\n");
    for (name, creature) in creatures {
        let _ = writeln!(text, "    {}:", line(name)?);
        let _ = writeln!(text, "      challenge_rating: {}", line(&creature.challenge_rating)?);
        let _ = writeln!(text, "      condition_immunities: {}", line(&creature.condition_immunities)?);
        let _ = writeln!(text, "      pack_tactics: {}", creature.pack_tactics);
        let _ = writeln!(text, "      attacks: {}", line(&creature.named(|entry| entry.attack.is_some()))?);
        let spelled = creature.spelled();
        let _ = writeln!(text, "      spelled: {}", line(&spelled)?);
        // A rule goes over a list, never over a map's names.
        let _ = writeln!(text, "      spellings: {}", line(&spelled.keys().collect::<Vec<_>>())?);
        let _ = writeln!(text, "      at_death: {}", line(&creature.named(|entry| entry.on_death))?);
        let at_turn_start = creature.named(|entry| entry.at_turn_start && entry.usable);
        if !at_turn_start.is_empty() {
            let _ = writeln!(text, "      at_turn_start: {}", line(&at_turn_start)?);
        }
        let _ =
            writeln!(text, "      recharges: {}", line(&creature.named(|entry| entry.recharge.is_some()))?);
        if creature.entries.is_empty() {
            text.push_str("      entries: {}\n");
        } else {
            text.push_str("      entries:\n");
        }
        for (name, entry) in &creature.entries {
            let _ = writeln!(text, "        {}: {}", line(name)?, line(entry)?);
        }
        let _ = writeln!(text, "      not_built: {}", line(&creature.not_built)?);
        let _ = writeln!(text, "      no_rule_needed: {}", line(&creature.no_rule_needed)?);
        let _ = writeln!(text, "      elsewhere: {}", line(&creature.elsewhere)?);
    }
    Ok(text)
}

const DEFINITION: &str = "  creature_entries:";
/// The definition it stands before.
const NEXT_DEFINITION: &str = "\n  beast_forms:\n";

/// `runtime` with its `creature_entries` replaced by `definition`, or given it.
fn with_definition(runtime: &str, definition: &str) -> Result<String> {
    let next = runtime.find(NEXT_DEFINITION).ok_or_else(|| error("the runtime has no beast_forms"))? + 1;
    let from = runtime[..next].rfind(&format!("\n{DEFINITION}\n")).map_or(next, |at| at + 1);
    Ok(format!("{}{definition}{}", &runtime[..from], &runtime[next..]))
}

/// A Challenge Rating as its place in order: 1/8 is 0.125.
fn rating(text: &str) -> f64 {
    let (whole, part) = text.split_once('/').unwrap_or((text, "1"));
    whole.parse::<f64>().unwrap_or(0.0) / part.parse::<f64>().unwrap_or(1.0)
}

fn not_built_list(creatures: &BTreeMap<String, Creature>) -> String {
    let mut rows: Vec<(f64, &str, &str, Vec<String>)> = Vec::new();
    let (mut whole, mut part, mut entries, mut named) = (0, 0, 0, 0);
    for creature in creatures.values() {
        let mut missing = Vec::new();
        for (name, entry) in &creature.entries {
            match (entry.usable, entry.not_built.is_empty()) {
                (true, true) => whole += 1,
                (true, false) => part += 1,
                (false, _) => entries += 1,
            }
            let words = entry.not_built.join(" ");
            match entry.usable {
                true if words.is_empty() => {}
                true => missing.push(format!("{name}, in part: {words}")),
                false => missing.push(format!("**{name}**: {words}")),
            }
        }
        let others = creature.not_built.iter().filter(|name| !creature.entries.contains_key(*name));
        let others: Vec<String> = others.map(|name| format!("**{name}**")).collect();
        named += others.len();
        missing.extend(others);
        if !missing.is_empty() {
            rows.push((
                rating(&creature.challenge_rating),
                &creature.challenge_rating,
                &creature.name,
                missing,
            ));
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(b.2)));
    let mut text = format!(
        "# What creatures can do that the rules don't carry out yet\n\n\
         Written by `cargo xtask srd-lite creatures` from the stat blocks the package carries. An entry in\n\
         bold does nothing yet; one marked \"in part\" does the rest of what the book says.\n\n\
         - Attacks and saves carried out whole: {whole}\n\
         - Carried out in part: {part}\n\
         - Attacks and saves not carried out: {entries}\n\
         - Traits, reactions and other entries not carried out: {named}\n"
    );
    let mut heading = "";
    for (_, rating, name, missing) in &rows {
        if *rating != heading {
            let _ = write!(text, "\n## Challenge Rating {rating}\n\n");
            heading = rating;
        }
        let _ = writeln!(text, "- {name}: {}", missing.join("; "));
    }
    text
}

/// Write the definition and the list, or with `check` fail when either would change.
pub(super) fn creatures(root: &Path, check: bool) -> Result<()> {
    let creatures = read_creatures(root)?;
    let runtime = read_text(&root.join(super::RUNTIME))?;
    let wanted = [
        (super::RUNTIME, with_definition(&runtime, &definition(&creatures)?)?, runtime),
        (NOT_BUILT, not_built_list(&creatures), read_text(&root.join(NOT_BUILT)).unwrap_or_default()),
    ];
    for (path, text, current) in wanted {
        if text == current {
            println!("unchanged {path}");
        } else if check {
            return Err(error(format!("{path} differs from the book: run `cargo xtask srd-lite creatures`")));
        } else {
            write(&root.join(path), text.as_bytes())?;
            println!("wrote {path}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        creatures, read_creature, read_creatures, read_entry, with_definition, Condition, Creature, Moves,
        Outcome,
    };
    use crate::util::root;

    fn hound() -> &'static str {
        "Medium Fiend, Lawful Evil AC 15 Initiative +1 (11) HP 58 (9d8 + 18) Immunities Fire; Poisoned Senses \
         Darkvision 60 ft. CR 3 (XP 700; PB +2) Traits Pack Tactics. The hound has Advantage on an attack roll. \
         Actions Multiattack. The hound makes two Bite attacks. Bite. Melee Attack Roll: +5, reach 5 ft. Hit: 7 \
         (1d8 + 3) Piercing damage plus 3 (1d6) Fire damage. Fire Breath (Recharge 5–6). Dexterity Saving Throw: \
         DC 12, each creature in a 15-foot Cone. Failure: 17 (5d6) Fire damage. Success: Half damage."
    }

    fn of(creature: &Creature, entry: &str) -> serde_json::Value {
        serde_json::to_value(&creature.entries[entry]).unwrap()
    }

    #[test]
    fn a_bite_and_a_breath_become_data() {
        let hound = read_creature("Hell Hound", hound()).unwrap();
        assert_eq!(hound.challenge_rating, "3");
        assert_eq!(hound.condition_immunities, ["poisoned"]);
        assert!(hound.pack_tactics);
        assert_eq!(hound.elsewhere, ["Multiattack"]);
        assert!(hound.not_built.is_empty());
        assert_eq!(
            of(&hound, "Bite"),
            serde_json::json!({"usable": true, "cost": "action",
                "attack": {"mode": "melee", "to_hit": 5, "reach": 5},
                "hit": {"damage": [{"dice": "d8", "count": 1, "die": "8", "modifier": 3, "damage_type": "piercing"},
                                   {"dice": "d6", "count": 1, "die": "6", "modifier": 0, "damage_type": "fire"}]}})
        );
        assert_eq!(
            of(&hound, "Fire Breath"),
            serde_json::json!({"usable": true, "cost": "action", "recharge": 5,
                "effects": [{"only": {}, "targets": {"area": {"shape": "cone", "feet": 15}},
                    "save": {"ability": "dexterity", "dc": 12},
                    "failure": {"damage": [{"dice": "5d6", "count": 5, "die": "6", "modifier": 0, "damage_type": "fire"}]},
                    "half_on_success": true}]})
        );
    }

    /// Words the reader doesn't know stay with the entry, and without its main effect it isn't usable.
    #[test]
    fn words_it_cannot_read_are_kept() {
        let strange = hound()
            .replace("plus 3 (1d6) Fire damage.", "plus 3 (1d6) Fire damage, and the target glows.")
            .replace("each creature in a 15-foot Cone", "each creature it dislikes")
            .replace("Pack Tactics. The hound has Advantage on an attack roll.", "Odd Gift. The hound hums.");
        let hound = read_creature("Hell Hound", &strange).unwrap();
        assert_eq!(hound.not_built, ["Odd Gift", "Fire Breath"]);
        assert!(hound.entries["Bite"].usable);
        assert_eq!(hound.entries["Bite"].not_built, ["the target glows"]);
        let breath = &hound.entries["Fire Breath"];
        assert!(!breath.usable);
        assert_eq!(
            breath.not_built,
            [
                "Dexterity Saving Throw: DC 12, each creature it dislikes.",
                "Failure: 17 (5d6) Fire damage.",
                "Success: Half damage."
            ]
        );
    }

    fn told(entries: &str) -> Creature {
        read_creature("Beast", &format!("CR 1 (XP 200; PB +2) Actions {entries}")).unwrap()
    }

    const BITE: &str = "Bite. Melee Attack Roll: +4, reach 5 ft. Hit: ";

    /// Who has to be Bloodied: a swarm that bites less, or the target of a hawk that bites more.
    #[test]
    fn the_book_says_who_is_bloodied() {
        let swarm = told(&format!(
            "{BITE}5 (2d4) Piercing damage, or 2 (1d4) Piercing damage if the swarm is Bloodied."
        ));
        let hawk = told(&format!(
            "{BITE}4 (1d4 + 2) Piercing damage, or 6 (1d8 + 2) Piercing damage if the target is Bloodied."
        ));
        assert!(!swarm.entries["Bite"].hit.bloodied_target);
        assert!(hawk.entries["Bite"].hit.bloodied_target);
        assert_eq!(hawk.entries["Bite"].hit.bloodied_damage[0].dice, "d8");
        let snakes = told(&format!(
            "{BITE}8 (1d8 + 4) Piercing damage—or 6 (1d4 + 4) Piercing damage if the swarm is Bloodied—plus 10 (3d6) Poison damage."
        ));
        let mimic = told(&format!(
            "{BITE}7 (1d8 + 3) Piercing damage—or 12 (2d8 + 3) Piercing damage if the target is Grappled by the mimic—plus 4 (1d8) Acid damage."
        ));
        let (snakes, mimic) = (&snakes.entries["Bite"], &mimic.entries["Bite"]);
        assert!(snakes.usable && mimic.usable);
        assert_eq!((snakes.hit.damage[1].dice.as_str(), mimic.hit.damage[1].dice.as_str()), ("3d6", "d8"));
        assert_eq!(snakes.hit.bloodied_damage[0].dice, "d4");
        assert_eq!(mimic.hit.held_damage[0].dice, "2d8");
    }

    /// A range printed in "feet" is a range, and a point named before the save is as far off as it says.
    #[test]
    fn a_range_and_a_point_are_as_far_as_the_book_says() {
        let djinni =
            told("Storm Bolt. Ranged Attack Roll: +9, range 120 feet. Hit: 13 (3d8) Thunder damage.");
        let bolt = djinni.entries["Storm Bolt"].attack.as_ref().unwrap();
        assert_eq!((bolt.range, bolt.long_range), (Some(120), Some(120)));
        assert!(djinni.entries["Storm Bolt"].not_built.is_empty());
        let ape = told(
            "Boulder Toss (Recharge 6). The ape hurls a boulder at a point it can see within 90 feet. Dexterity Saving Throw: DC 17, each creature in a 5-foot-radius Sphere centered on that point. Failure: 24 (7d6) Bludgeoning damage.",
        );
        let toss = &ape.entries["Boulder Toss"];
        assert!(toss.not_built.is_empty());
        let area = toss.effects[0].targets.as_ref().unwrap().area.as_ref().unwrap();
        assert_eq!((area.shape.as_str(), area.feet, area.within), ("sphere", 5, Some(90)));
    }

    /// A name of any length closes a clause, and what a grapple or a curse brings is read with it.
    #[test]
    fn what_follows_a_push_a_grapple_and_a_curse_is_read() {
        let breath = |words: &str| {
            let text =
                format!("Breath. Strength Saving Throw: DC 12, each creature in a 30-foot Cone. {words}");
            told(&text).entries["Breath"].clone()
        };
        let named = |read: &Outcome| {
            let ends = |c: &Condition| (c.ends.with.clone().unwrap_or_default(), c.ends.rounds.unwrap_or(0));
            let row = |c: &Condition| format!("{} {:?}", c.condition, ends(c));
            read.conditions.iter().map(row).collect::<Vec<String>>()
        };
        let pushed = breath("Failure: The target is pushed up to 30 feet straight away from the old bronze dragon and has the Prone condition.");
        assert!(pushed.usable && pushed.not_built.is_empty());
        assert_eq!(pushed.effects[0].failure.moves, Some(Moves { toward: false, feet: 30 }));
        assert_eq!(named(&pushed.effects[0].failure), [r#"prone ("", 0)"#]);
        let whelm = breath("Failure: 22 (4d8 + 4) Bludgeoning damage. If the target is a Large or smaller creature, it has the Grappled condition (escape DC 14). Until the grapple ends, the target has the Restrained condition, is suffocating, and takes 9 (2d8) Bludgeoning damage at the start of each of its turns.");
        assert_eq!(
            named(&whelm.effects[0].failure_also[0].outcome),
            [r#"grappled ("", 0)"#, r#"restrained ("grappled", 0)"#]
        );
        assert_eq!(whelm.not_built, ["Until the grapple ends, the target is suffocating, and takes 9 (2d8) Bludgeoning damage at the start of each of its turns."]);
        let cursed = breath("Failure: 13 (3d8) Psychic damage, and the target is cursed for 1 hour. Until the curse ends, the target has the Charmed and Poisoned conditions.");
        assert_eq!(named(&cursed.effects[0].failure), [r#"charmed ("", 600)"#, r#"poisoned ("", 600)"#]);
        assert_eq!(cursed.not_built, ["the target is cursed"]);
    }

    #[test]
    fn what_happens_as_a_turn_starts_is_an_area_around_the_creature() {
        let traits = |text: &str| read_entry("Traits", "Stench", text).unwrap();
        let ghast = traits("Constitution Saving Throw: DC 10, any creature that starts its turn in a 5-foot Emanation originating from the ghast. Failure: The target has the Poisoned condition until the start of its next turn. Success: The target is immune to this ghast’s Stench for 24 hours.");
        assert!(ghast.usable && ghast.at_turn_start && !ghast.while_able);
        assert_eq!(ghast.effects[0].targets.as_ref().unwrap().area.as_ref().unwrap().feet, 5);
        assert!(ghast.effects[0].immune_after_success);
        let hag = traits("Wisdom Saving Throw: DC 11, any Beast or Humanoid that starts its turn within 30 feet of the hag and can see the hag’s true form. Failure: The target has the Frightened condition until the start of its next turn.");
        let seen = hag.effects[0].targets.as_ref().unwrap();
        assert!(hag.at_turn_start && seen.must_see_source);
        assert_eq!(seen.only.types, ["beast", "humanoid"]);
        let fiend = traits("The pit fiend emanates an aura in a 20- foot Emanation while it doesn’t have the Incapacitated condition. Wisdom Saving Throw: DC 21, any enemy that starts its turn in the aura. Failure: The target has the Frightened condition until the start of its next turn.");
        assert!(fiend.usable && fiend.at_turn_start && fiend.while_able && fiend.not_built.is_empty());
        let near = fiend.effects[0].targets.as_ref().unwrap();
        assert!(near.enemies && near.area.as_ref().unwrap().feet == 20);
    }

    #[test]
    fn a_song_holds_whom_it_catches_while_the_creature_concentrates() {
        let harpy = "The harpy sings a magical melody, which lasts until the harpy’s Concentration ends on it. Wisdom Saving Throw: DC 11, each Humanoid and Giant in a 300-foot Emanation originating from the harpy when the song starts. Failure: The target has the Charmed condition until the song ends and repeats the save at the end of each of its turns. While Charmed, the target has the Incapacitated condition and ignores the Luring Song of other harpies. If the target is more than 5 feet from the harpy, the target moves on its turn toward the harpy by the most direct route, trying to get within 5 feet of the harpy. It doesn’t avoid Opportunity Attacks; however, before moving into damaging terrain (such as lava or a pit) and whenever it takes damage from a source other than the harpy, the target repeats the save. Success: The target is immune to this harpy’s Luring Song for 24 hours.";
        let song = read_entry("Actions", "Luring Song", harpy).unwrap();
        assert!(song.usable && song.concentration && song.not_built.is_empty(), "{song:?}");
        let effect = &song.effects[0];
        let whom = effect.targets.as_ref().unwrap();
        assert_eq!(whom.only.types, ["humanoid", "giant"]);
        assert!(whom.not_while_affected && whom.area.as_ref().unwrap().feet == 300);
        let ends = &effect.failure.conditions[0].ends;
        assert!(ends.song && ends.save_each_turn && effect.immune_after_success);
        // Any other words keep the whole entry with the Game Master.
        let other = harpy.replace("by the most direct route", "at a run");
        assert!(!read_entry("Actions", "Luring Song", &other).unwrap().usable);
    }

    /// An effect is never harsher than the book because the words that end it went unread.
    #[test]
    fn what_ends_a_condition_is_read() {
        let poison = "Constitution Saving Throw: DC 12.";
        let bite = |words: &str| {
            let text = format!("{BITE}3 (1d6) Piercing damage. If the target is a creature, it is subjected to the following effect. {poison} {words}");
            told(&text).entries["Bite"].clone()
        };
        let turns = bite("Failure: The target has the Poisoned condition. While Poisoned, the target can’t regain Hit Points, and it repeats the save at the end of each of its turns, ending the effect on itself on a success. After 1 minute, it succeeds automatically.");
        let ends = &turns.effects[0].failure.conditions[0].ends;
        assert_eq!((ends.save_each_turn, ends.rounds), (true, Some(10)));
        assert_eq!(turns.not_built, ["While Poisoned, the target can’t regain Hit Points"]);
        let days = bite("First Failure: The target has the Poisoned condition. While Poisoned, the target glows, and it repeats the save every 24 hours that elapse, ending the effect on itself on a success.");
        assert_eq!(days.effects[0].failure.conditions[0].ends.long_rest_save.as_ref().unwrap().dc, 12);
        let stone = bite("First Failure: The target has the Restrained condition. The target repeats the save at the end of its next turn if it is still Restrained, ending the effect on itself on a success. Second Failure: The target has the Petrified condition, instead of the Restrained condition, for 24 hours.");
        assert_eq!(stone.effects[0].second_failure.conditions[0].ends.rounds, Some(14_400));
        let web = bite("Failure: The target has the Restrained condition until the web is destroyed (AC 10; HP 5; Vulnerability to Fire damage; Immunity to Bludgeoning, Poison, and Psychic damage).");
        let web = web.effects[0].failure.conditions[0].ends.destroyed.clone().unwrap();
        assert_eq!((web.name.as_str(), web.armor_class, web.hit_points), ("web", 10, 5));
        assert_eq!(web.vulnerabilities, ["fire"]);
        assert_eq!(web.immunities, ["bludgeoning", "poison", "psychic"]);
        let rest = told(&format!("{BITE}3 (1d6) Piercing damage, and the target has the Poisoned condition. Whenever the Poisoned target finishes a Long Rest, it is subjected to the following effect. Constitution Saving Throw: DC 15. Failure: The target glows. Success: The Poisoned condition ends."));
        let rest = &rest.entries["Bite"];
        assert_eq!(rest.hit.conditions[0].ends.long_rest_save.as_ref().unwrap().dc, 15);
        assert!(rest.effects.is_empty());
        assert_eq!(rest.not_built, ["Failure: The target glows."]);
    }

    /// A save that would bring nothing isn't asked for, and a roar with three effects isn't one roar.
    #[test]
    fn what_the_rules_would_get_wrong_is_left_out() {
        let bite = told(&format!("{BITE}3 (1d6) Piercing damage. If the target is a Humanoid, it is subjected to the following effect. Constitution Saving Throw: DC 11. Failure: The target is cursed."));
        assert!(bite.entries["Bite"].usable && bite.entries["Bite"].effects.is_empty());
        assert_eq!(
            bite.entries["Bite"].not_built,
            ["Failure: The target is cursed", "Constitution Saving Throw: DC 11."]
        );
        let roar = told("Roar (3/Day). The beast roars. Whenever it roars, the roar has a different effect, as detailed below: First Roar. Wisdom Saving Throw: DC 20, each enemy in a 500-foot Emanation originating from the beast. Failure: The target has the Frightened condition for 1 minute. Third Roar. Constitution Saving Throw: DC 20, each enemy in a 500-foot Emanation originating from the beast. Failure: The target has the Prone condition.");
        assert_eq!(roar.entries.len(), 1);
        assert_eq!(roar.not_built, ["Roar"]);
    }

    #[test]
    fn the_definition_is_put_in_once() {
        let runtime = "definitions:\n  weapons:\n    club: {}\n  beast_forms:\n    ape: {}\n";
        let first = with_definition(runtime, "  creature_entries:\n    ape: {}\n").unwrap();
        assert_eq!(
            first,
            runtime.replace("  beast_forms", "  creature_entries:\n    ape: {}\n  beast_forms")
        );
        let second = with_definition(&first, "  creature_entries:\n    bat: {}\n").unwrap();
        assert_eq!(second, first.replacen("    ape: {}", "    bat: {}", 1));
    }

    /// The runtime holds what the book says, and every entry of every stat block is accounted for.
    #[test]
    fn the_checked_in_creatures_match_the_book() {
        let root = root();
        let read = read_creatures(&root).unwrap();
        assert_eq!(read.len(), 330);
        let empty: Vec<_> = read
            .values()
            .filter(|c| c.entries.is_empty() && c.not_built.is_empty() && c.no_rule_needed.is_empty())
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(empty, Vec::<&str>::new());
        creatures(&root, true).unwrap();
    }
}
