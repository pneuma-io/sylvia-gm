//! The update test before a build is played: small campaigns that the last build saved take the
//! rules of this one.
//!
//! `SYLVIA_MAKE_SAVES=<folder>` at the last build's commit plays two fights and keeps their
//! campaigns in the folder: one between two turns, one with a cast open. `SYLVIA_TAKE_SAVES=<folder>`
//! at the new commit takes each through the update as a player would: preview, adopt, close and
//! open Sylvia, Resume, one turn. Without the folders the two tests play nothing.

use super::*;

/// A fight an earlier build saves after `saved`, the first step. `then` is the turn after the update.
struct Saved {
    id: &'static str,
    /// The player's character, and their saved state.
    character: (J, J),
    saved: J,
    /// The dice of the first step, then those of the turn after the update.
    rolls: [Vec<J>; 2],
    then: J,
}

fn fights() -> [Saved; 2] {
    let initiative = || rolled(20, &[15, 5]);
    [
        Saved {
            id: "saved-fight",
            character: rift_member(1, "bram", Some("player_character")),
            saved: step("I wait.", vec![wolf(), bram_faces_the_wolf_beside(vec![])], json!([committed(1)])),
            rolls: [initiative(), Vec::new()],
            then: step(
                "I put my sword away.",
                vec![tool("end_combat_turn", json!({})), the_fight_stops()],
                json!([committed(0), committed(1)]),
            ),
        },
        Saved {
            id: "saved-cast",
            character: rift_member(0, "neri", Some("companion")),
            saved: json!({"kind": "gm_turn", "message": "Neri starts a cutting verse.", "stopped": true,
                          "replies": [wolf(), neri_faces_the_wolf(), tool("begin_srd_spell_action", the_verse())],
                          "expect": [committed(2)]}),
            rolls: [initiative(), the_wolf_fails_its_save().to_vec()],
            then: the_cast_settles(),
        },
    ]
}

impl Saved {
    fn scenario(&self, steps: Vec<J>, rolls: &[J], played: usize) -> J {
        let (participant, state) = &self.character;
        let who = participant["id"].as_str().unwrap();
        json!({
            "id": self.id, "description": "A fight the last build saved takes these rules.", "covers": [],
            "initial_state": [{"key": "entities", "value": {who: state}},
                              {"key": "state", "value": rift_state("../..")}],
            "participants": [participant], "rolls": rolls, "played": played, "steps": steps
        })
    }
}

fn folder(variable: &str) -> Option<PathBuf> {
    let folder = std::env::var_os(variable).map(PathBuf::from);
    if folder.is_none() {
        println!("{variable} names no folder: nothing is played");
    }
    folder
}

#[test]
fn this_build_makes_saves_for_the_next() {
    let Some(folder) = folder("SYLVIA_MAKE_SAVES") else { return };
    for fight in fights() {
        let result = play_then(fight.scenario(vec![fight.saved.clone()], &fight.rolls[0], 0), |directory| {
            passes_startup_check(directory);
            copy_tree(directory, &folder.join(fight.id));
        });
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
        println!("SAVED {}", fight.id);
    }
}

#[test]
fn the_last_builds_saves_take_these_rules() {
    let Some(folder) = folder("SYLVIA_TAKE_SAVES") else { return };
    let expects = |compatible: bool| {
        json!({"kind": "rules_update", "expect": [
            {"subject": "receipt", "path": ["preview", "compatible"], "equals": compatible},
            {"subject": "receipt", "path": ["state_kept"], "equals": true}]})
    };
    for fight in fights() {
        let play = |steps: Vec<J>, rolls: &[J], sources: &dyn Fn(&Path) -> BundledSources| {
            let mut all = vec![fight.saved.clone()];
            all.extend(steps);
            let scratch = Scratch::new(fight.id);
            copy_tree(&folder.join(fight.id), &scratch.0);
            let result = play_through_updates_in(
                &scratch,
                Vec::new,
                fight.scenario(all, rolls, 1),
                |package| vec![sources(package)],
                passes_startup_check,
            );
            assert!(passed(&result), "{}: {}", fight.id, serde_json::to_string_pretty(&result).unwrap());
        };
        let mut adopts = expects(true);
        adopts["expect"]
            .as_array_mut()
            .unwrap()
            .push(json!({"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"}));
        play(
            vec![
                adopts,
                json!({"kind": "reopen"}),
                json!({"kind": "resume", "expect": []}),
                fight.then.clone(),
            ],
            &fight.rolls[1],
            &|_| BundledSources::from_repository_root(&repository()),
        );
        println!("TAKEN {}", fight.id);
        play(vec![expects(false)], &[], &|package| srd_lite_with_runtime(package, without_the_wolfs_rating));
        println!("REFUSED a removal in {}", fight.id);
    }
}

/// The rules without one field of one creature, which a campaign may have saved. No schema of the rules asks
/// for this one, so without it they are still rules.
fn without_the_wolfs_rating(yaml: &str) -> String {
    let field = "      challenge_rating: ";
    let wolf = yaml.find("\n    \"Wolf\":\n").expect("the wolf's entry");
    let at = wolf + yaml[wolf..].find(field).expect("its rating");
    let end = at + yaml[at..].find('\n').expect("the line's end") + 1;
    format!("{}{}", &yaml[..at], &yaml[end..])
}
