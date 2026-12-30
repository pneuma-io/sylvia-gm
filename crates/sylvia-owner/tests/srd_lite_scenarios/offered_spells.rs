//! Every spell the Combat map's buttons offer a character of level 1 to 7, pressed as the page presses it: with
//! what the button lists, on a creature it can be cast on.

use super::*;
use sylvia_app::action_sequences::{PlayerActionAnswer, PlayerActionRequest};
use sylvia_app::authority::direct_actions::player_action;
use sylvia_app::authority::options::player_options;
use sylvia_app::authority::snapshots;
use sylvia_domain::authority::ActionStatus;
use sylvia_store::{AuthorityStore, StoreHandle};

const CAMPAIGN: &str = "scenario-campaign";

/// A level 7 character of one class: the class, its ability and the spells it knows.
type Knows = (String, String, Vec<String>);

/// Every spell of the rules in `root` that the map can offer at level 7 or below, shared out over characters who may
/// know them.
fn casters(root: &Path) -> Vec<Knows> {
    let text = std::fs::read_to_string(root.join("rulesets/srd-lite/runtime/ruleset.yaml")).unwrap();
    let rules = sylvia_base::yaml::safe_load(&text).unwrap().to_json().unwrap();
    let rules = &rules["definitions"];
    let headers = &rules["spell_casting"];
    let contracts = &rules["srd_lite_recipient_contracts"];
    let mut offered: std::collections::BTreeSet<String> =
        rules["srd_map_cast_choices"].as_object().unwrap().keys().cloned().collect();
    for group in ["r6", "r7", "r8", "r9"] {
        let spells = &contracts[group]["spells"];
        let keys = spells.as_object().map(|spells| spells.keys().cloned().collect::<Vec<_>>());
        let names =
            || spells.as_array().unwrap().iter().map(|one| one.as_str().unwrap().to_owned()).collect();
        offered.extend(keys.unwrap_or_else(names));
    }
    let mut left: Vec<String> = offered
        .into_iter()
        .filter(|spell| rules["spells"][spell]["base_level"].as_i64().is_some_and(|level| level <= 4))
        .collect();
    let mut casters = Vec::new();
    while !left.is_empty() {
        let before = left.len();
        for class in ["bard", "cleric", "druid", "ranger", "sorcerer", "warlock", "wizard"] {
            let source = &rules["spell_grants"][class];
            let at_level_7 = |field: &str| source[field][6].as_u64().unwrap();
            let mut room = [at_level_7("cantrips"), at_level_7("prepared")];
            let (knows, others) = left.into_iter().partition::<Vec<_>, _>(|spell| {
                let header = &headers[spell];
                let level = header["level"].as_u64().unwrap();
                let room = &mut room[usize::from(level > 0)];
                let fits = header["classes"].as_array().unwrap().contains(&json!(class))
                    && level <= at_level_7("max_level")
                    && *room > 0;
                *room -= u64::from(fits);
                fits
            });
            left = others;
            if !knows.is_empty() {
                casters.push((class.to_owned(), source["ability"].as_str().unwrap().to_owned(), knows));
            }
        }
        assert!(left.len() < before, "no class grants {left:?}");
    }
    casters
}

/// Neri as `knows` says, with what her spells need and slots up to level 4, facing the wolf. Beside her Bram is hurt
/// and poisoned, Oren died just now and Mara is dying.
fn party((class, ability, spells): &Knows) -> (Vec<J>, J, J) {
    let (member, mut mara) = rift_member(2, "mara", Some("companion"));
    mara["hp"] = json!(0);
    mara["conditions"] = json!(["unconscious", "prone"]);
    let mut cast = NeriCast::new("shillelagh", "", "cantrip", json!({}))
        .edit(|neri| {
            holds_a_quarterstaff(neri);
            for slot in ["spell_slot_1", "spell_slot_2", "spell_slot_3", "spell_slot_4"] {
                neri["resources"][slot] = json!(2);
                neri["resource_maxima"][slot] = json!(2);
            }
        })
        .wolf_at(5.0)
        .with_bram([0.0, 5.0, 0.0])
        .with("oren", [5.0, 5.0, 0.0], bram_just_died())
        .with("mara", [0.0, -5.0, 0.0], mara);
    cast.members.push(member);
    cast.others[0].2["hp"] = json!(1);
    cast.others[0].2["conditions"] = json!(["poisoned"]);
    cast.others[0].2["creature_type"] = json!("humanoid");
    let (mut neri, mut state) = cast.caster(None);
    neri["data"]["level"] = json!(7);
    neri["data"]["classes"] = json!([{"id":class,"level":7}]);
    neri["data"]["spellcasting_grants"] = json!([{"ability":ability,"source":class,"spells":spells}]);
    if class == "wizard" {
        neri["data"]["wizard_spellbook"] = json!(spells);
    }
    state["prepared_spells"] = json!(spells);
    let materials = [
        ("bless", "holy-symbol", 500),
        ("chromatic_orb", "diamond", 5000),
        ("revivify", "diamond", 30000),
        ("stoneskin", "diamond-dust", 10000),
    ];
    for (spell, item, worth) in materials {
        if spells.iter().any(|known| known == spell) {
            carries_material(&mut state, item, &format!("{spell}.1"), worth);
        }
    }
    // Nobody casts in armor they aren't trained for.
    state["worn_armor"] = J::Null;
    let mut entities = json!({"neri": state});
    let mut bodies = vec![body("neri", [0.0; 3], "humanoid"), body("wolf-1", cast.wolf_at, "beast")];
    for (other, at, state) in &cast.others {
        entities[*other] = state.clone();
        bodies.push(body(other, *at, "humanoid"));
    }
    let mut participants = vec![neri];
    participants.extend(cast.members);
    (participants, entities, field(bodies))
}

/// The fight Neri's turn opens, saved.
fn fight(id: &str, knows: &Knows) -> J {
    let (participants, entities, scene) = party(knows);
    json!({"id":id,"description":"A caster who knows spells the map offers.","covers":[],
        "initial_state":[{"key":"entities","value":entities}],"participants":participants,
        "rolls":[{"sides":20,"value":15},{"sides":20,"value":5}],
        "steps":[{"kind":"gm_turn","message":"I face the wolf.","replies":[wolf(),
            tool("start_combat_encounter_entities",json!({"first_actor":"neri","second_actor":"wolf-1",
                "first_surprised":false,"second_surprised":false,"tie_winner":"first","combat_scenes":[scene]})),
            {"kind":"narration","text":"The wolf snarls."}],
            "expect":[{"subject":"receipt","path":["status"],"equals":"committed"}]}]})
}

/// `ask` of a copy of the campaign saved in `directory`.
fn on_a_copy<T>(directory: &Path, ask: impl AsyncFnOnce(&StoreHandle) -> T) -> T {
    let copy = Scratch::new("offered-spell");
    let name = "campaign.sqlite3";
    std::fs::copy(directory.join(name), copy.0.join(name)).unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let path = copy.0.join(name);
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let answer = runtime.block_on(ask(&store));
    drop(store);
    let _ = thread.join();
    answer
}

/// Neri's map buttons that cast a spell, as the page reads them.
async fn cast_buttons(store: &StoreHandle) -> Vec<J> {
    let sources = BundledSources::from_repository_root(&repository());
    let bundled = std::sync::Arc::new(BundledPackages::new(sources));
    let options = json!(player_options(store, &bundled, CAMPAIGN, &json!([])).await.unwrap());
    let neri = options["characters"].as_array().unwrap().iter().find(|one| one["id"] == "neri").unwrap();
    let casts = |option: &&J| option["casts"].as_array().is_some_and(|casts| !casts.is_empty());
    neri["options"].as_array().unwrap().iter().filter(casts).cloned().collect()
}

/// Press `action` with `selection`: `None` when the cast went through or waits for a choice, else what the player reads.
async fn press(store: &StoreHandle, action: &J, selection: &J) -> Option<String> {
    let revision = snapshots::snapshot(store, CAMPAIGN).await.unwrap().state.revision;
    let mut request = PlayerActionRequest {
        campaign_id: CAMPAIGN.into(),
        source: json!({"kind":"panel","surface_id":"srd-coordinate-map","action_id":action}),
        operation_id: format!("press-{selection}"),
        expected_revision: revision,
        selection: selection.clone(),
        session_id: None,
        confirmation: None,
        preview_only: true,
    };
    let answer = match player_action(store, "offered-spells", &request).await {
        Ok(PlayerActionAnswer::Preview(preview)) => {
            request.preview_only = false;
            request.confirmation = preview["confirmation"].as_str().map(str::to_owned);
            player_action(store, "offered-spells", &request).await
        }
        answer => answer,
    };
    if answer.is_err() {
        let now = snapshots::snapshot(store, CAMPAIGN).await.unwrap().state.revision;
        assert_eq!(now, revision, "a refused press saves nothing");
    }
    match answer {
        Ok(PlayerActionAnswer::Receipt(receipt)) if receipt.status == ActionStatus::Committed => None,
        Ok(PlayerActionAnswer::AwaitingChoice(_)) => None,
        Ok(other) => Some(format!("{other:?}").chars().take(600).collect()),
        Err(error) => {
            let error = error.into_coded();
            Some(format!("{}: {}", error.code, error.message))
        }
    }
}

/// Press every spell the map offers each of [`casters`] in the fight saved with the rules in `root`: at the lowest slot
/// it lists, with the first of each choice, on the first creature that takes it. What the player reads of each spell
/// that isn't cast.
fn refused_spells(root: &Path, name: &str) -> Vec<(String, Vec<String>)> {
    let mut refused = Vec::new();
    for knows in &casters(root) {
        let result = play_package(
            fight(&format!("{name}-{}", knows.0), knows),
            |_| BundledSources::from_repository_root(root),
            |directory| {
                let buttons = on_a_copy(directory, async |store| cast_buttons(store).await);
                let mut offered = std::collections::BTreeSet::new();
                for button in &buttons {
                    for cast in button["casts"].as_array().unwrap() {
                        let spell = cast["spell"].as_str().unwrap();
                        if !offered.insert(spell.to_owned()) {
                            continue;
                        }
                        let told =
                            on_a_copy(directory, async |store| press_on_each(store, button, cast).await);
                        if !told.is_empty() {
                            refused.push((spell.to_owned(), told));
                        }
                    }
                }
                assert_eq!(offered.len(), knows.2.len(), "{}: the map offers {offered:?}", knows.0);
            },
        );
        assert!(passed(&result), "{result:?}");
    }
    refused
}

/// Press `button` for `cast` on one creature after the other, until it goes through: what the player read before
/// that, or nothing.
async fn press_on_each(store: &StoreHandle, button: &J, cast: &J) -> Vec<String> {
    let spell = cast["spell"].as_str().unwrap();
    let mut selection = json!({"map_revision":1,"actor":"neri","spell":spell,"slot":cast["slot"]});
    for (input, choice) in button["choices"].as_object().into_iter().flatten() {
        if let Some(first) = choice["per"]["values"][spell]["values"].get(0) {
            selection["choices"][input] = first["value"].clone();
        }
    }
    let everyone = ["wolf-1", "bram", "neri", "oren", "mara"];
    let aims = match button["action"].as_str().unwrap() {
        "cast-self" => vec![json!({})],
        "cast-point" => vec![json!({"aim_point":[30,0,0]})],
        "cast-direction" => vec![json!({"orientation":[1,0]})],
        "cast-group" => everyone.map(|one| json!({"targets":[one]})).to_vec(),
        _ => everyone.map(|one| json!({"target":one})).to_vec(),
    };
    let mut told = Vec::new();
    for aim in aims {
        let mut selection = selection.clone();
        selection.as_object_mut().unwrap().extend(aim.as_object().unwrap().clone());
        match press(store, &button["action"], &selection).await {
            None => return Vec::new(),
            Some(words) => told.push(words),
        }
    }
    told
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn every_spell_the_map_offers_is_cast() {
    let refused = refused_spells(&repository(), "offered");
    assert!(refused.is_empty(), "{refused:#?}");
}

/// The buttons of an older ruleset ask for less than its rules need. The player reads that, and what to do instead.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_spell_an_older_ruleset_cannot_cast_from_the_map_says_what_to_do() {
    for (spell, told) in refused_spells(&repository().join("tests/fixtures/shipped-0.4.2"), "older") {
        for words in told {
            for unclear in ["parameter", "Check input", "package"] {
                assert!(!words.contains(unclear), "{spell}: {words}");
            }
        }
    }
}
