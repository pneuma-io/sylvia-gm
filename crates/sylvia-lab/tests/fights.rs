//! Every fight in `lab/fights` on the bundled rules as they are here, without the page or a browser: it
//! reads only what the rules keep, and its enemies play a whole round. A change to the rules runs this
//! crate's tests and not the `lab` part, so this is where a change that stops a fight shows.

use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::Json;
use sylvia_lab::fight::{Fight, Rule, Test};
use sylvia_lab::make::{make, SAVED};
use sylvia_lab::Lab;

/// The made fight's session, as `make` names it.
const SESSION: &str = "combat-lab-session";

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A fight's folder and file, its Ruleset's archive, and where to make it.
struct Case {
    folder: PathBuf,
    fight: Fight,
    archive: Vec<u8>,
    scratch: Scratch,
}

impl Case {
    fn read(folder: PathBuf) -> Self {
        let fight = Fight::read(&std::fs::read(folder.join("fight.json")).unwrap()).unwrap();
        let archive = BundledPackages::new(BundledSources::from_repository_root(&repository()))
            .bundled_ruleset_update_archive(&fight.package)
            .unwrap()
            .expect("a bundled Ruleset");
        static CASES: AtomicU32 = AtomicU32::new(0);
        let case = CASES.fetch_add(1, Ordering::Relaxed);
        let name = format!("sylvia-lab-fights-{}-{case}", std::process::id());
        let scratch = Scratch(std::env::temp_dir().join(name));
        Self { folder, fight, archive, scratch }
    }

    /// The tools the enemies' rules called until the fight stopped, in order. The player only presses Go on,
    /// each time a creature's second turn waits for them.
    fn plays(&self, fight: &Fight) -> Result<Vec<String>, String> {
        // One fight at a time: the dice it rolls are the whole process's.
        static DICE: Mutex<()> = Mutex::new(());
        let _dice = DICE.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = std::fs::remove_dir_all(&self.scratch.0);
        make(fight, &self.folder, &self.archive, &self.scratch.0)?;
        self.goes_on(fight)?;
        let saved = rusqlite::Connection::open(self.scratch.0.join(SAVED)).unwrap();
        // `setup-<n>-<option>` and `again<n>-<n>-<option>` are a rule's calls; the fight's own setup and the
        // engine's steps have other names.
        let mut calls = saved
            .prepare(
                "SELECT tool_name FROM actions WHERE status = 'committed' AND \
                 (action_id GLOB 'setup-[0-9]*-[0-9]*' OR action_id GLOB 'again[0-9]*-[0-9]*-[0-9]*') \
                 ORDER BY rowid",
            )
            .unwrap();
        let calls = calls.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        Ok(calls)
    }

    /// Press Go on in the made fight until it ends, as the page does.
    fn goes_on(&self, fight: &Fight) -> Result<(), String> {
        let path = self.scratch.0.join(SAVED);
        let (campaign, turn): (String, String) = rusqlite::Connection::open(&path)
            .unwrap()
            .query_row("SELECT campaign_id, turn_id FROM turns WHERE status = 'open'", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        let mut lab = Lab::open(&path, fight.clone(), &repository(), Some(i128::from(fight.dice)))?;
        let mut call = |method: &str, params: Json| {
            let reply = lab.call(method, &params);
            if reply["ok"] == true {
                Ok(reply["result"].clone())
            } else {
                Err(format!("{method}: {}", reply["error"]["message"]))
            }
        };
        let mut pressed = 0;
        while call("fight_ending", json!({"campaignId": campaign}))?.is_null() {
            pressed += 1;
            let attempt = format!("again{pressed}");
            let message = format!("{attempt}-message");
            call(
                "submit_session_input",
                json!({
                    "sessionId": SESSION, "turnId": turn, "attemptId": attempt, "messageId": message,
                    "userText": "Go on.", "playerActionId": null, "automaticResponse": false
                }),
            )?;
            while call("response_step", json!({}))?["running"] == true {}
        }
        Ok(())
    }
}

/// `fight` where the heroes only end their turns, stopped after `rounds`. Its last rule is the one that ends
/// an enemy's turn; without what it asks of the enemy, it ends anyone's.
fn with_idle_heroes(fight: &Fight, rounds: f64) -> (Fight, Rule) {
    let test = |value, above| Test { value, is: None, is_not: None, at_most: None, above };
    let mut fight = fight.clone();
    let ends = fight.turns.last().unwrap().clone();
    let mut idle = ends.clone();
    let of_the_enemy = |test: &Test| {
        let text = json!([test.value, test.is, test.is_not]).to_string();
        ends.each.iter().any(|name| text.contains(&format!("{{{name}}}")))
    };
    idle.when.retain(|test| !of_the_enemy(test));
    idle.each.clear();
    fight.turns.push(idle);
    fight.names.insert("the round".into(), vec![json!("combat"), json!("round")]);
    let mut stop = fight.endings[0].clone();
    stop.when = vec![test(json!("{the round}"), Some(rounds))];
    fight.endings.push(stop);
    (fight, ends)
}

#[test]
fn every_enemy_acts_in_every_round() {
    let fights = std::fs::read_dir(repository().join("lab/fights")).unwrap();
    for folder in fights.map(|entry| entry.unwrap().path()) {
        let case = Case::read(folder);
        let name = case.folder.display();
        let (fight, ends) = with_idle_heroes(&case.fight, 2.0);
        let calls = case.plays(&fight).unwrap_or_else(|why| panic!("{name}: {why}"));
        let turns: Vec<&[String]> = calls.split(|tool| *tool == ends.tool).collect();
        let acted = turns.iter().filter(|turn| !turn.is_empty()).count();
        let enemies = case.fight.cast[&ends.each[0]].len();
        println!("{name}: {turns:?}");
        assert_eq!(
            acted,
            2 * enemies,
            "{name}: turns in two rounds in which an enemy did something: {turns:?}"
        );

        // The same fight, asking for a field the rules don't keep, isn't made.
        let mut lost = case.fight.clone();
        lost.names.insert("lost".into(), vec![json!("combat"), json!("a field nobody keeps")]);
        let why = case.plays(&lost).unwrap_err();
        assert!(why.contains("{lost}") && why.contains("a field nobody keeps"), "{name}: {why}");
    }
}

/// The wolves' fight, where a hero beside a wolf walks away from it: the wolf snaps at them once, and
/// their move goes on. (Every step of a Reaction is the enemy's to play, so a rule that asks for one
/// again and again would hold the fight there.)
#[test]
fn a_wolf_snaps_once_at_a_hero_who_walks_away() {
    let case = Case::read(repository().join("lab/fights/wolves"));
    let (mut fight, _) = with_idle_heroes(&case.fight, 1.0);
    // The grey wolf stands beside Bram.
    let start = fight.setup.iter_mut().find_map(|call| call.parameters.get_mut("combat_scenes")).unwrap();
    let wolf = start[0]["entities"].as_array_mut().unwrap().iter_mut().find(|one| one["id"] == "grey-wolf");
    wolf.unwrap()["position"] = json!([-22.5, -2.5, 0]);
    let walks_away = json!({
        "about": "a hero beside a wolf walks away from it",
        "each": ["foe", "hero"],
        "when": [
            {"value": "{phase}", "is": "turn_active"},
            {"value": "{turn_of}", "is": "{hero}"},
            {"value": "{hero_hp}", "above": 0},
            {"value": "{movement}", "above": 20},
            {"value": {"gap": ["{foe_at}", "{hero_at}"]}, "at_most": 5}
        ],
        "tool": "move_srd_scene_creature",
        "places": {"from": "{hero_at}", "toward": [0, 25, 0], "within": "{movement}", "beside": 5, "spacing": 5},
        "parameters": {"actor_state": "{hero}", "destination": "{place}", "mode": "walk"}
    });
    let ends_a_turn = fight.turns.len() - 1;
    fight.turns.insert(ends_a_turn, serde_json::from_value(walks_away).unwrap());
    let calls = case.plays(&fight).unwrap();
    println!("{calls:?}");
    let snaps: Vec<&[String]> =
        calls.windows(2).filter(|pair| pair[0] == "prepare_srd_coordinate_opportunity").collect();
    assert!(!snaps.is_empty(), "a hero left a wolf's reach: {calls:?}");
    assert!(snaps.iter().all(|pair| pair[1] == "resolve_opportunity_attack"), "{calls:?}");
}
