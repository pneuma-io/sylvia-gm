//! Every fight in `lab/fights` on the bundled rules as they are here, without the page or a browser: it
//! reads only what the rules keep, and its enemies play a whole round. A change to the rules runs this
//! crate's tests and not the `lab` part, so this is where a change that stops a fight shows.

use serde_json::json;
use std::path::{Path, PathBuf};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_lab::fight::{Fight, Rule, Test};
use sylvia_lab::make::{make, SAVED};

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
        let name = format!("sylvia-lab-fights-{}", std::process::id());
        let scratch = Scratch(std::env::temp_dir().join(name));
        Self { folder, fight, archive, scratch }
    }

    /// The tools the enemies' rules called until the fight stopped, in order.
    fn plays(&self, fight: &Fight) -> Result<Vec<String>, String> {
        let _ = std::fs::remove_dir_all(&self.scratch.0);
        make(fight, &self.folder, &self.archive, &self.scratch.0)?;
        let saved = rusqlite::Connection::open(self.scratch.0.join(SAVED)).unwrap();
        // `setup-<n>-<option>` is a rule's call; the fight's own setup and the engine's steps have other names.
        let mut calls = saved
            .prepare(
                "SELECT tool_name FROM actions WHERE action_id GLOB 'setup-[0-9]*-[0-9]*' \
                 AND status = 'committed' ORDER BY rowid",
            )
            .unwrap();
        let calls = calls.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        Ok(calls)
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
