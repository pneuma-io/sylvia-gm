//! A Setting on a small ruleset takes over the rules file and the record of a much larger installed
//! version, as the Builder's skill describes: `copy_library_source` for both, then publication. The
//! rulesets are made up. However large the file, one look into it with `inspect_library_sources`
//! answers no more than one into a small file.

use serde_json::{json, Value as Json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_agent::builder::source_tools::{library_source_copy_tool, library_source_tool, LibrarySources};
use sylvia_agent::builder::tools::ToolSpec;
use sylvia_app::builder_store::BlockingStore;
use sylvia_app::library_sources::LibrarySourceReader;
use sylvia_app::package_library::install_package_archive;
use sylvia_app::package_materialization::{materialize_package_archive, NormalizedPackageDraft};
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_app::setting_materializer::materialize_setting_draft;
use sylvia_base::JsonMap;
use sylvia_domain::package_library::PackageCandidate;
use sylvia_domain::DomainError;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle};

const RULES: &str = "example.ferry-rules";

const FERRY: &str = r#"format: 1
id: example.ferry-rules
version: 1.0.0
label: Ferry Rules
publisher: Example author
mechanic_families:
  cast_off:
    parameters: []
    pre_conditions: []
    effects: []
    narrative: {}
public_actions:
- name: leave_the_quay
  family: cast_off
  description: Leave the quay.
  configure: {}
  capability: example.ferry-rules.ferry
  state_predicates: []
  turn_statuses: [open]
  writers: [dm]
  reference_availability: included
  gameplay_resolution: engine_family
  deterministic_part: null
  gm_part: null
private_mechanics: []
definitions: {}
participant_artifacts:
- kind: passenger
  schema_id: example.ferry-rules.passenger.v1
  schema:
    $id: example.ferry-rules.passenger.v1
    type: object
    properties: {name: {type: string}}
    required: [name]
    additionalProperties: false
operating_guide: null
"#;

/// The ferry rules at `version`: `lines` lines of timetable in the rules file, and `berths` named
/// berths a passenger may have in each of four decks, in the record.
fn ferry(version: &str, lines: usize, berths: usize) -> NormalizedPackageDraft {
    let source = FERRY.replacen("version: 1.0.0", &format!("version: {version}"), 1);
    let mut draft = compile_ruleset_source(source.as_bytes()).expect("the ferry rules compile").draft;
    let runtime = draft.payloads.iter_mut().find(|(path, _)| path == "runtime/ruleset.yaml");
    let runtime = &mut runtime.expect("a ruleset has a runtime").1;
    let text = String::from_utf8(std::mem::take(runtime)).unwrap();
    let mut timetable = "\ndefinitions:\n".to_owned();
    for line in 0..lines {
        if line % 1_000 == 0 {
            timetable.push_str(&format!("  page_{}:\n", line / 1_000));
        }
        timetable
            .push_str(&format!("  - the ferry of hour {line} calls at the north quay and the salt market\n"));
    }
    assert_eq!(text.matches("\ndefinitions: {}\n").count(), 1, "{text}");
    *runtime = text.replacen("\ndefinitions: {}\n", &timetable, 1).into_bytes();
    let decks = &mut draft.record["participant_artifacts"][0]["schema"]["properties"];
    for deck in 0..4 {
        let names: Vec<String> = (0..berths).map(|berth| format!("berth {deck}-{berth:05}")).collect();
        decks[format!("deck_{deck}")] = json!({"type": "string", "enum": names});
    }
    draft
}

/// The installed packages as the Builder's tools read them.
struct Library(BlockingStore);

impl Library {
    fn reader(&self) -> LibrarySourceReader<'_, BlockingStore> {
        LibrarySourceReader { owner: &self.0, ruleset_id: RULES.into(), setting_id: None }
    }
}

fn domain(error: StoreError) -> DomainError {
    match error {
        StoreError::Coded(coded) => DomainError::command_rejected_with(coded.message, coded.code, Vec::new()),
        other => DomainError::value(other.to_string()),
    }
}

impl LibrarySources for Library {
    fn candidates(&self, query: &str) -> Result<Vec<JsonMap>, DomainError> {
        self.reader().candidates(query).map_err(domain)
    }
    fn files(&self, candidate_id: &str) -> Result<JsonMap, DomainError> {
        self.reader().files(candidate_id).map_err(domain)
    }
    fn read(&self, candidate_id: &str, path: &str) -> Result<JsonMap, DomainError> {
        self.reader().read(candidate_id, path).map_err(domain)
    }
    fn record(&self, candidate_id: &str, prefix: &str) -> Result<JsonMap, DomainError> {
        self.reader().record(candidate_id, prefix).map_err(domain)
    }
}

fn use_tool(tool: &ToolSpec, params: &Json) -> Json {
    let answer = (tool.handler)(params.as_object().unwrap()).unwrap_or_else(|error| panic!("{error}"));
    serde_json::to_value(answer).unwrap()
}

struct Desk {
    store: BlockingStore,
    workspace: PathBuf,
    small: PackageCandidate,
    large: PackageCandidate,
}

/// A store with a small and a large version of the ferry rules, and an empty Setting draft.
fn desk() -> (Desk, sylvia_store::StoreThread) {
    let workspace = Path::new(env!("CARGO_TARGET_TMPDIR")).join("large-library-source");
    let _ = std::fs::remove_dir_all(&workspace);
    let world = workspace.join("setting-draft/files");
    std::fs::create_dir_all(&world).unwrap();
    std::fs::write(world.join("world.md"), "# The river\n\nThe ferry crosses it.\n").unwrap();
    let database = workspace.join("authority.sqlite3");
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let store = BlockingStore::new(handle);
    let install = |draft, id: &'static str| {
        let archive = materialize_package_archive(&[draft]).expect("it archives").archive;
        store.run(move |store| install_package_archive(store, &archive, id)).expect("it installs")
    };
    let small = install(ferry("1.0.0", 600, 1), "small");
    let large = install(ferry("2.0.0", 140_000, 20_000), "large");
    (Desk { store, workspace, small, large }, thread)
}

#[test]
fn a_large_record_and_rules_file_are_copied_and_published() {
    let (desk, thread) = desk();
    let library: Arc<dyn LibrarySources> = Arc::new(Library(desk.store.clone()));
    let (copy, inspect) = (
        library_source_copy_tool(Arc::clone(&library), &desk.workspace).unwrap(),
        library_source_tool(library).unwrap(),
    );

    // One look into the large file is as short as one into the small file, and says how to read on.
    let look = |candidate: &PackageCandidate, offset: usize, limit: usize| {
        use_tool(
            &inspect,
            &json!({
                "action": "read", "candidate_id": candidate.candidate_id(), "path": "ruleset/runtime/ruleset.yaml",
                "offset": offset, "limit": limit,
            }),
        )
    };
    for limit in [8_000, 50_000_000] {
        let (short, long) = (look(&desk.small, 0, limit), look(&desk.large, 0, limit));
        let kept = limit.min(32_000);
        for (answer, at_least) in [(&short, 32_001), (&long, 8 * 1024 * 1024 + 1)] {
            assert_eq!(answer["content"].as_str().unwrap().chars().count(), kept);
            assert_eq!(answer["next_offset"], json!(kept));
            assert!(
                answer["total_characters"].as_u64().unwrap() >= at_least,
                "{}",
                answer["total_characters"]
            );
        }
        let (short, long) = (short.to_string().len(), long.to_string().len());
        assert!(long < short + 1_000, "the answers are {short} and {long} bytes");
    }
    let total = usize::try_from(look(&desk.large, 0, 1)["total_characters"].as_u64().unwrap()).unwrap();
    let last = look(&desk.large, total - 5, 8_000);
    assert_eq!((last["content"].as_str().unwrap().len(), &last["next_offset"]), (5, &Json::Null));

    let record = format!("setting-draft/package-records/{RULES}.json");
    for (kind, source, destination, more_than) in [
        ("file", "ruleset/runtime/ruleset.yaml", "setting-draft/ruleset-files/runtime/ruleset.yaml", 8),
        ("editable_record", "ruleset", record.as_str(), 2),
    ] {
        let copied = use_tool(
            &copy,
            &json!({
                "candidate_id": desk.large.candidate_id(), "expected_closure_sha256": desk.large.closure_sha256(),
                "source_type": kind, "source_path": source, "destination_path": destination,
            }),
        );
        let bytes = copied["bytes_written"].as_u64().unwrap_or_else(|| panic!("{kind}: {copied}"));
        assert!(bytes > more_than * 1024 * 1024, "{kind} is {bytes} bytes");
        assert!(copied.to_string().len() < 1_000, "the copy's text isn't sent back");
    }

    let (id, title) = ("example.river", "The River");
    let chosen = desk.small.candidate_id();
    let built = materialize_setting_draft(&desk.store, &desk.workspace, chosen, id, "1.0.0", title)
        .expect("the Setting takes both");
    let archive = built.archive;
    let published = desk.store.run(move |store| install_package_archive(store, &archive, "river")).unwrap();
    let rules = published.package_lock().entries().iter().find(|entry| entry.package_id() == RULES).unwrap();
    assert_eq!(rules.version(), "2.0.0", "the Setting is on the larger rules");
    drop((desk, copy, inspect));
    thread.join();
}
