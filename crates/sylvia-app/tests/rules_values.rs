//! A value the maker writes and the rules know better (`replaces` in a character validation), with a
//! made-up ruleset of sailors: the rules' value takes its place when a sailor is made, the maker is
//! told, and a saved sailor keeps what they have.

use serde_json::{json, Value as J};
use std::path::{Path, PathBuf};
use sylvia_app::compatible_character_copy::{
    authored_character_state, copy_compatible_character, CopyDestination,
};
use sylvia_app::initial_character_state::{
    materialize_initial_character_state, validate_initial_character_contract, verify_initial_character_state,
};
use sylvia_app::reusable_participants::{
    load_reusable_participant, save_reusable_participant, validate_reusable_participant_draft,
    ReusableParticipant,
};
use sylvia_domain::authority::{PackageLockEntry, PackageRole};
use sylvia_domain::campaign_plan::PackageBinding;
use sylvia_domain::package_library::{participant_schema_sha256, ParticipantArtifactDeclaration};
use sylvia_domain::DomainResult;

/// A new hand's stamina is 8 and their grit, and one more when they were born at sea. The maker writes
/// it, and `wakeful` and `tired` follow from it.
fn replaces() -> J {
    json!([{"set": {"field": "stamina.most", "value": "rules._stamina"},
            "condition": "participant.voyages == 0", "from": "rules._from"}])
}

fn program(replaces: &J) -> J {
    let mut program = json!({
        "description": "A new hand's stamina is 8 and their grit.",
        "definitions": {"grit": {"Heron": 3, "Gull": 0}},
        "effects": [
            {"set": {"field": "_grit", "value": "definitions.grit[participant.port]"}},
            {"set": {"field": "_stamina", "value": "8 + _grit"}},
            {"set": {"field": "_from", "value": "'8 + grit ' + text(_grit)"}},
            {"require": {"condition": "state.stamina.wakeful == state.stamina.most",
                         "error": "A new sailor is rested."}},
        ],
    });
    if !replaces.is_null() {
        program["replaces"] = replaces.clone();
    }
    program
}

fn state_schema() -> J {
    json!({"type": "object", "additionalProperties": false, "required": ["stamina", "tired"], "properties": {
        "stamina": {"type": "object", "additionalProperties": false, "required": ["most", "wakeful"],
                    "properties": {"most": {"type": "integer", "minimum": 1}, "wakeful": {"type": "integer"}}},
        "tired": {"type": "boolean"}}})
}

fn calculations() -> Vec<J> {
    vec![
        json!({"set": {"field": "stamina.wakeful", "value": "state.stamina.most"}}),
        json!({"set": {"field": "tired", "value": "state.stamina.most < 9"}}),
    ]
}

fn sailor(voyages: i64) -> J {
    json!({"name": "Ondine", "port": "Heron", "voyages": voyages})
}

fn made(voyages: i64, written: i64, program: &J) -> DomainResult<J> {
    materialize_initial_character_state(
        &sailor(voyages),
        json!({"stamina": {"most": written}}).as_object().unwrap(),
        state_schema().as_object().unwrap(),
        &calculations(),
        Some(program),
        None,
    )
    .map(J::Object)
}

fn rested(most: i64) -> J {
    json!({"stamina": {"most": most, "wakeful": most}, "tired": most < 9})
}

#[test]
fn the_rules_value_takes_the_written_ones_place_and_the_rest_follows_it() {
    let program = program(&replaces());
    for written in [4, 11, 30] {
        assert_eq!(made(0, written, &program).unwrap(), rested(11), "written {written}");
    }
    assert_eq!(made(2, 4, &program).unwrap(), rested(4), "an old hand's is the maker's to say");
}

/// Without `replaces` a written value stays, whatever the rules' own would be.
#[test]
fn a_ruleset_that_replaces_nothing_keeps_what_was_written() {
    assert_eq!(made(0, 4, &program(&J::Null)).unwrap(), rested(4));
}

#[test]
fn a_saved_sailor_keeps_the_value_they_have() {
    let program = program(&replaces());
    let saved = rested(4);
    let kept = verify_initial_character_state(
        &sailor(0),
        saved.as_object().unwrap(),
        state_schema().as_object().unwrap(),
        &calculations(),
        Some(&program),
        None,
    );
    assert_eq!(J::Object(kept.unwrap()), saved);
}

/// A value the rules can't work out refuses a sailor being made, and never one already saved.
#[test]
fn a_value_that_cant_be_worked_out_refuses_only_a_new_sailor() {
    let unknown =
        program(&json!([{"set": {"field": "stamina.most", "value": "participant.rank"}, "from": "'rank'"}]));
    let refused = made(0, 4, &unknown).unwrap_err();
    let [why] = refused.diagnostics() else { panic!("{refused:?}") };
    assert_eq!(why.path.as_deref(), Some("initial_state_validation.replaces[0].set.value"));
    let saved = rested(4);
    verify_initial_character_state(
        &sailor(0),
        saved.as_object().unwrap(),
        state_schema().as_object().unwrap(),
        &calculations(),
        Some(&unknown),
        None,
    )
    .expect("a saved sailor is as good as ever");
}

#[test]
fn a_ruleset_that_declares_one_wrongly_is_refused_and_told_where() {
    let most = |value: &str| json!({"set": {"field": "stamina.most", "value": value}, "from": "'rest'"});
    let at = |path: &str| format!("initial_state_validation.replaces{path}");
    let mut unsaid = most("8");
    unsaid.as_object_mut().unwrap().shift_remove("from");
    let mut extra = most("8");
    extra["unless"] = json!("false");
    for (declared, path) in [
        (json!([]), at("")),
        (json!({}), at("")),
        (json!([unsaid]), at("[0].from")),
        (json!([extra]), at("[0]")),
        (json!([most("8"), most("9")]), at("[1].set.field")),
        (json!([most("campaign_state.state.rest")]), at("[0].set.value")),
        (json!([{"set": {"field": "tired", "value": "false"}, "from": "'rest'"}]), at("[0].set.field")),
        (json!([{"set": {"field": "stamina", "value": "{}"}, "from": "'rest'"}]), at("[0].set.field")),
        (json!([{"set": {"field": "vigour", "value": "8"}, "from": "'rest'"}]), at("[0].set.field")),
    ] {
        let refused = validate_initial_character_contract(
            state_schema().as_object().unwrap(),
            &calculations(),
            Some(&program(&declared)),
        )
        .expect_err(&format!("{declared} is refused"));
        let paths: Vec<_> = refused.diagnostics().iter().filter_map(|one| one.path.clone()).collect();
        assert_eq!(paths, [path], "{declared}: {refused:?}");
    }
}

struct Library {
    root: PathBuf,
    package: PackageLockEntry,
    setting: PackageBinding,
}

impl Library {
    fn new(name: &str) -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("rules-values-{name}"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a fresh folder");
        let hash = "a".repeat(64);
        let package =
            PackageLockEntry::new("example.sailors", "1.0.0", &hash, PackageRole::Primary, 0, vec![], vec![]);
        Self {
            root,
            package: package.expect("a package"),
            setting: PackageBinding {
                package_id: "example.harbour".into(),
                version: "1.0.0".into(),
                content_sha256: "b".repeat(64),
            },
        }
    }

    fn path(&self) -> &Path {
        &self.root
    }

    fn save(&self, written: i64, declaration: &ParticipantArtifactDeclaration) -> ReusableParticipant {
        save_reusable_participant(
            self.path(),
            &format!("sailor-{written}"),
            "player_character",
            "A new hand.",
            &json!("Ondine has never been to sea."),
            &sailor(0),
            &json!({"stamina": {"most": written}}),
            &self.package,
            declaration,
            &self.setting,
            None,
            None,
            None,
        )
        .expect("the sailor is saved")
    }

    fn load(&self, id: &str, declaration: &ParticipantArtifactDeclaration) -> ReusableParticipant {
        load_reusable_participant(self.path(), id, &self.package, declaration, &self.setting, None, None)
            .expect("the sailor is read back")
    }
}

fn declaration(replaces: &J) -> ParticipantArtifactDeclaration {
    let schema = json!({"type": "object", "properties": {
        "name": {"type": "string"}, "port": {"type": "string"}, "voyages": {"type": "integer"}}});
    let (schema, state, program) = (
        schema.as_object().unwrap().clone(),
        state_schema().as_object().unwrap().clone(),
        program(replaces).as_object().unwrap().clone(),
    );
    let hash = participant_schema_sha256(&schema, Some(&state), &calculations(), Some(&program)).unwrap();
    ParticipantArtifactDeclaration::new(
        &json!("sailor"),
        &json!("example.sailors.sailor.v1"),
        &json!(hash),
        schema,
        Some(state),
        calculations().iter().map(|one| one.as_object().unwrap().clone()).collect(),
        Some(program),
    )
    .expect("the declaration")
}

/// What the maker is told of a draft: every value the rules know, with what was written.
#[test]
fn a_draft_says_what_was_written_and_what_it_is_now() {
    let draft = validate_reusable_participant_draft(
        "player_character",
        "A new hand.",
        &json!("Ondine has 4 stamina."),
        &sailor(0),
        &json!({"stamina": {"most": 4}}),
        &declaration(&replaces()),
        None,
        None,
    )
    .expect("the draft is good");
    assert_eq!(J::Object(draft.entity_state), rested(11));
    let told: Vec<J> = draft.rules_values.iter().map(|value| value.as_payload()).collect();
    assert_eq!(told, [json!({"field": "stamina.most", "written": 4, "value": 11, "from": "8 + grit 3"})]);
    assert!(draft.rules_values[0].differs());
}

#[test]
fn a_saved_sailor_says_what_the_value_is_made_of() {
    let (library, declaration) = (Library::new("saved"), declaration(&replaces()));
    let saved = library.save(4, &declaration);
    assert_eq!(J::Object(saved.entity_state.clone()), rested(11));
    assert_eq!(saved.rules_values[0].written, json!(4), "their maker hears what it was");
    let read = library.load(&saved.artifact_id, &declaration);
    assert_eq!(read.made_of(), Some(json!({"stamina.most": "8 + grit 3"})));
}

/// A sailor saved before the rules worked it out is read, and copied, as they are. Nothing says their
/// own number is made of the rules' parts.
#[test]
fn a_copy_of_a_saved_sailor_is_the_same_sailor() {
    let library = Library::new("copied");
    let older = library.save(4, &declaration(&J::Null));
    let now = declaration(&replaces());
    let copy = copy_compatible_character(
        library.path(),
        &older,
        &older.content_sha256,
        &CopyDestination {
            operation_id: "the-copy",
            package: &library.package,
            declaration: &now,
            campaign_setting: &library.setting,
            setting_character_schema: None,
        },
    )
    .expect("the copy is made");
    assert_eq!(J::Object(copy.entity_state.clone()), rested(4));
    let read = library.load(&copy.artifact_id, &now);
    assert_eq!((J::Object(read.entity_state.clone()), read.made_of()), (rested(4), None));
    assert!(authored_character_state(&read.entity_state, &now).is_ok());
    // A Plan's own Character File is told of the same way: advice, and the file as it was.
    let [warning] = &read.rules_warnings()[..] else { panic!("one line of advice") };
    assert_eq!([&warning["written"], &warning["value"]], [&json!(4), &json!(11)]);
    assert_eq!(library.load(&library.save(5, &now).artifact_id, &now).rules_warnings(), Vec::new());
}
