//! What stays in memory of the rules a player's campaigns use, with more versions open than are kept.
//! A program of its own: it counts what the whole process keeps and reads.

use std::path::Path;
use std::sync::Arc;
use sylvia_app::authority::actions::{execute_action, ActionExecution};
use sylvia_app::authority::campaign_creation::{create_campaign, CampaignCreate};
use sylvia_app::authority::campaign_rules_update::preview_campaign_rules_update;
use sylvia_app::authority::content_reads::catalog;
use sylvia_app::campaign_library_selection::character_state_reference;
use sylvia_app::package_library::install_package_archive;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::package_mechanic::ControlNames;
use sylvia_app::package_runtime::{kept_runtimes, PACKAGE_RUNTIME_BYTE_LIMIT};
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_app::runtime_warmup::{read_runtime, that_fit, warm};
use sylvia_domain::authority::{ActionCommand, WriterRole};
use sylvia_domain::package_library::PackageCandidate;
use sylvia_store::tool_cache::{PackageIdentity, KEPT_RULES_BYTE_BUDGET};
use sylvia_store::{AuthorityStore, StoreHandle};

/// How many of the largest runtimes are kept.
const KEPT: usize = KEPT_RULES_BYTE_BUDGET / PACKAGE_RUNTIME_BYTE_LIMIT;

const BELL: &str = "format: 1
id: example.bell-rules
version: 1.0.0
label: Bell Rules
publisher: Example author
mechanic_families:
  ring:
    parameters: []
    pre_conditions: []
    effects:
    - set: {field: _swung, value: 'true'}
    narrative: {}
public_actions:
- name: ring_bell
  family: ring
  description: Ring the bell.
  configure: {}
  capability: example.bell-rules.ring
  state_predicates: []
  turn_statuses: [open]
  writers: [dm]
  reference_availability: included
  gameplay_resolution: engine_family
  deterministic_part: null
  gm_part: null
private_mechanics: []
definitions: {}
participant_artifacts: []
operating_guide: null
";

/// The bell rules at `version`, their runtime made as large as Sylvia accepts by a comment, which also
/// makes it another file for each version: equal ones would share one parse.
fn install(store: &AuthorityStore, version: usize) -> PackageCandidate {
    let source = BELL.replacen("version: 1.0.0", &format!("version: 1.0.{version}"), 1);
    let mut draft = compile_ruleset_source(source.as_bytes()).expect("the bell ruleset compiles").draft;
    let (_, runtime) =
        draft.payloads.iter_mut().find(|(path, _)| path == "runtime/ruleset.yaml").expect("a runtime");
    runtime.extend_from_slice(format!("\n# {version} ").as_bytes());
    runtime.resize(PACKAGE_RUNTIME_BYTE_LIMIT - 1, b'.');
    runtime.push(b'\n');
    let archive = materialize_package_archive(&[draft]).expect("it archives").archive;
    install_package_archive(store, &archive, &format!("bell-{version}")).expect("it installs")
}

fn package(candidate: &PackageCandidate) -> PackageIdentity {
    let entry = &candidate.package_lock().entries()[0];
    (entry.package_id().to_owned(), entry.version().to_owned(), entry.sha256().to_owned())
}

/// Opens the campaign's tools and rings its bell, once more each time.
async fn play(store: &StoreHandle, campaign: &str, turn: &str) {
    sylvia_app::authority::turns::open_turn(store, campaign, turn).await.unwrap();
    assert_eq!(catalog(store, campaign, false).await.unwrap().len(), 1);
    let revision = sylvia_app::authority::snapshots::snapshot(store, campaign).await.unwrap().state.revision;
    let ring = ActionCommand {
        campaign_id: campaign.into(),
        action_id: turn.into(),
        idempotency_key: turn.into(),
        owner_id: "test-owner".into(),
        writer: WriterRole::Dm,
        expected_revision: revision,
        turn_id: turn.into(),
        package_id: "example.bell-rules".into(),
        tool_name: "ring_bell".into(),
        parameters: sylvia_base::JsonMap::new(),
        initiating_session_id: None,
    };
    let rung = execute_action(store, "test-owner", &ring).await.unwrap();
    let ActionExecution::Receipt(rung) = rung else { panic!("ringing asks nothing") };
    assert_eq!(rung.result["status"], "committed", "{:?}", rung.result);
    sylvia_app::authority::turns::complete_turn(store, campaign, turn).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rules_are_let_go_past_the_budget_and_no_pass_reads_them_in_circles() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("kept-rules");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();

    // A campaign on each of one version more than is kept.
    let versions = KEPT + 1;
    let (mut candidates, mut campaigns) = (Vec::new(), Vec::new());
    for version in 0..versions {
        let candidate = store.call(move |store| Ok(install(store, version))).await.unwrap();
        let lock = candidate.package_lock().clone();
        let new = CampaignCreate::new("The bell", WriterRole::Dm, lock, "turn-0");
        let campaign = create_campaign(&store, &new).await.unwrap().campaign_id;
        sylvia_app::authority::turns::complete_turn(&store, &campaign, "turn-0").await.unwrap();
        candidates.push(candidate);
        campaigns.push(campaign);
    }

    // A reply still using the first version's rules keeps them, and gets the same answers, after they
    // are let go everywhere else.
    play(&store, &campaigns[0], "turn-1").await;
    let mut held = catalog(&store, &campaigns[0], true).await.unwrap();
    let checker = held.remove(0).check_player_action.expect("a tool checks a player's action");
    for campaign in &campaigns[1..] {
        play(&store, campaign, "turn-1").await;
    }
    let first = package(&candidates[0]);
    store.tool_cache().with(|cache| {
        assert_eq!((cache.kept_packages(), cache.kept_tools()), (KEPT, KEPT));
        assert!(cache.tool(&first, "ring_bell").is_none(), "the version used longest ago is let go");
    });
    assert_eq!(checker.evaluate("1 + 1", &ControlNames::from([])), Some(2.into()));
    drop(checker);

    // The first campaign again: its rules are read again, once, and answer as before.
    let before = kept_runtimes().read;
    play(&store, &campaigns[0], "turn-2").await;
    let kept = kept_runtimes();
    assert_eq!((kept.parsed, kept.prepared, kept.read), (KEPT, KEPT, before + 1));

    // Opening Sylvia warms as many versions as are kept, and the campaigns on them read none again.
    let mut runtimes = Vec::new();
    for candidate in &candidates {
        let wanted = package(candidate);
        let reading = wanted.clone();
        let bytes = store.call(move |store| read_runtime(store, &reading)).await.unwrap().unwrap();
        runtimes.push((wanted, bytes));
    }
    let warmed = that_fit(&[], runtimes.clone());
    assert_eq!(warmed.len(), KEPT);
    assert!(that_fit(&warmed, runtimes[KEPT..].to_vec()).is_empty());
    warm(&warmed, None);
    let before = kept_runtimes().read;
    for turn in ["turn-3", "turn-4"] {
        for campaign in &campaigns[..KEPT] {
            play(&store, campaign, turn).await;
        }
    }
    assert_eq!(kept_runtimes().read, before);

    // An update's preview needs the old and the new rules at once.
    for _ in 0..2 {
        let newest = candidates[KEPT].candidate_id();
        preview_campaign_rules_update(&store, &campaigns[KEPT - 1], newest).await.unwrap();
    }
    assert!(kept_runtimes().read <= before + 1, "only the new rules are read, and once");

    // A list of saved characters, one on each version, reads each version's rules once at most.
    let wanted: Arc<Vec<PackageIdentity>> = Arc::new(candidates.iter().map(package).collect());
    let mut read = Vec::new();
    for _ in 0..3 {
        let wanted = Arc::clone(&wanted);
        let list = move |store: &mut AuthorityStore| {
            for (id, version, sha256) in wanted.iter() {
                assert_eq!(character_state_reference(store, id, version, sha256)?, None);
            }
            Ok(())
        };
        store.call(list).await.unwrap();
        read.push(kept_runtimes().read);
    }
    assert_eq!(read[1..], [read[0], read[0]]);

    drop((runtimes, warmed, store));
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let _ = std::fs::remove_dir_all(&folder);
}
