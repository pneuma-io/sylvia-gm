//! A control for each feature a character can use (`sylvia_app::authority::feature_controls`),
//! from the one Lantern Post's panel declares for them all. The campaign is real: installed,
//! created, saved in SQLite, closed and opened again. The features are read from the ruleset, so
//! one added there is played here without a line written for it.

use serde_json::{json, Value as J};
use std::path::Path;
use std::sync::Arc;
use sylvia_agent::builder::ruleset_tests::prepare_campaign;
use sylvia_app::authority::actions::{execute_action, ActionExecution};
use sylvia_app::authority::campaign_creation::create_campaign;
use sylvia_app::authority::campaign_panels::campaign_panels;
use sylvia_app::authority::direct_actions::{
    player_action, player_action_availability, PlayerActionAnswer, PlayerActionRequest,
};
use sylvia_app::authority::options::player_options;
use sylvia_app::authority::snapshots;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_domain::authority::{ActionCommand, ActionStatus, WriterRole};
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

const SOURCE: &str = include_str!("../../sylvia-app/tests/lantern_post/ruleset-source.yaml");
const CAMPAIGN: &str = "lantern-night";
const PACKAGE: &str = "example.lantern-post";
const TURN: &str = "scenario-turn-0";
const OWNER: &str = "post-owner";
const PANEL: &str = "couriers";
/// The panel's one control for every feature.
const USE: &str = "use";
/// The map, and its one control for every feature used on somebody chosen there.
const MAP: &str = "street";
const AIM: &str = "aim";

/// A campaign in its own folder, deleted when the test ends.
struct Post {
    store: StoreHandle,
    thread: Option<StoreThread>,
    folder: std::path::PathBuf,
    sequence: usize,
}

impl Drop for Post {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

async fn open(path: &Path) -> (StoreHandle, StoreThread) {
    let path = path.join("post.sqlite3");
    tokio::task::spawn_blocking(move || {
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None))
    })
    .await
    .unwrap()
    .unwrap()
}

impl Post {
    /// Ann, a lampwright of rank 3, and Bo, a runner of rank 3, on a dark night.
    async fn new(name: &str) -> Self {
        Self::of(name, SOURCE).await
    }

    /// The same post, by the rules in `source`.
    async fn of(name: &str, source: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("sylvia-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let draft = compile_ruleset_source(source.as_bytes()).expect("Lantern Post compiles").draft;
        let archive = materialize_package_archive(&[draft]).expect("Lantern Post archives").archive;
        let courier = |id: &str, name: &str, trade: &str| {
            json!({"id": id, "kind": "courier", "schema_id": "example.lantern-post.courier.v1",
                   "data": {"name": name, "control": "player", "trades": [{"id": trade, "rank": 3}]}})
        };
        let scenario = json!({
            "participants": [courier("ann", "Ann", "lampwright"), courier("bo", "Bo", "runner")],
            "initial_state": [
                {"key": "state", "value": {"dark": true, "ticks": 0}},
                {"key": "entities", "value": {"ann": {"oil": 1, "knacks": [], "turns": 1},
                                              "bo": {"oil": 1, "knacks": [], "turns": 1}}},
                {"key": "combat", "value": {"turns_running": true, "walking": "bo"}},
                {"key": "street", "value": street()},
            ],
        });
        let (store, thread) = open(&folder).await;
        let mut create =
            prepare_campaign(&store, &archive, scenario.as_object().unwrap()).await.expect("prepared");
        create.campaign_id = Some(CAMPAIGN.into());
        create_campaign(&store, &create).await.expect("created");
        Self { store, thread: Some(thread), folder, sequence: 0 }
    }

    /// Closes the campaign's file and opens it again.
    async fn reopen(&mut self) {
        // The handle can't be moved out while it is in use, so an unused one takes its place.
        let spare = self.folder.join("spare");
        std::fs::create_dir_all(&spare).unwrap();
        let (nothing, spare_thread) = open(&spare).await;
        drop(std::mem::replace(&mut self.store, nothing));
        let thread = self.thread.take().unwrap();
        let _ = tokio::task::spawn_blocking(move || thread.join()).await;
        let (store, thread) = open(&self.folder).await;
        drop(std::mem::replace(&mut self.store, store));
        self.thread = Some(thread);
        let _ = tokio::task::spawn_blocking(move || spare_thread.join()).await;
    }

    async fn revision(&self) -> i64 {
        snapshots::snapshot(&self.store, CAMPAIGN).await.unwrap().state.revision
    }

    async fn courier(&self, id: &str) -> J {
        self.couriers().await[id].clone()
    }

    async fn couriers(&self) -> J {
        let state = snapshots::snapshot(&self.store, CAMPAIGN).await.unwrap().state.state;
        state[&format!("{PACKAGE}.entities")].clone()
    }

    /// Every option of a courier, after the steps in `queued`.
    async fn options(&self, courier: &str, queued: &J) -> Vec<J> {
        let options = json!(player_options(&self.store, &nothing_bundled(), CAMPAIGN, queued).await.unwrap());
        let of = options["characters"].as_array().unwrap().iter().find(|item| item["id"] == courier);
        of.and_then(|item| item["options"].as_array()).cloned().unwrap_or_default()
    }

    /// Those for features.
    async fn offered(&self, courier: &str, queued: &J) -> Vec<J> {
        let mut listed = self.options(courier, queued).await;
        let used = [USE, AIM].map(|control| format!("{control}."));
        listed.retain(|option| used.iter().any(|used| option["action"].as_str().unwrap().starts_with(used)));
        listed
    }

    /// The player's press of a feature's button, with the first of each thing it asks them to pick.
    async fn press(&mut self, courier: &str, feature: &str) -> Result<(), String> {
        let offered = self.offered(courier, &json!([])).await;
        let option = offered.iter().find(|option| option["action"] == source(feature)["action_id"]);
        self.press_with(courier, feature, option.map_or(J::Null, first_picks)).await
    }

    async fn press_with(&mut self, courier: &str, feature: &str, picks: J) -> Result<(), String> {
        self.press_as(feature, selection(courier, feature, &picks)).await
    }

    async fn press_as(&mut self, feature: &str, selection: J) -> Result<(), String> {
        self.sequence += 1;
        let request = PlayerActionRequest {
            campaign_id: CAMPAIGN.into(),
            source: source(feature),
            operation_id: format!("press-{}", self.sequence),
            expected_revision: self.revision().await,
            selection,
            session_id: None,
            confirmation: None,
            preview_only: false,
        };
        match player_action(&self.store, OWNER, &request).await {
            Ok(PlayerActionAnswer::Receipt(receipt)) => {
                assert_eq!(receipt.status, ActionStatus::Committed, "{feature}");
                Ok(())
            }
            Ok(_) => panic!("{feature} asks nothing"),
            Err(error) => Err(error.into_coded().message),
        }
    }

    /// The Game Master's call of `tool`.
    async fn call(&mut self, tool: &str, parameters: J) {
        self.sequence += 1;
        let command = ActionCommand {
            campaign_id: CAMPAIGN.into(),
            action_id: format!("call-{}", self.sequence),
            idempotency_key: format!("key-{}", self.sequence),
            owner_id: OWNER.into(),
            writer: WriterRole::Dm,
            expected_revision: self.revision().await,
            turn_id: TURN.into(),
            package_id: PACKAGE.into(),
            tool_name: tool.into(),
            parameters: parameters.as_object().cloned().unwrap(),
            initiating_session_id: None,
        };
        match execute_action(&self.store, OWNER, &command).await {
            Ok(ActionExecution::Receipt(receipt)) => {
                assert_eq!(receipt.status, ActionStatus::Committed, "{tool}")
            }
            other => panic!("{tool}: {other:?}"),
        }
    }
}

/// The street the couriers stand in, on a map whose bodies carry the couriers' own ids.
fn street() -> J {
    let courier = |id: &str, x: i64| {
        json!({"id": id, "map_id": "street", "position": [x, 5, 0],
               "footprint": {"kind": "circle", "radius": 1}, "height": 6, "facing": [1, 0], "active": true,
               "movement": "blocking", "visibility": "clear",
               "metadata": {"player": {"label": id, "kind": "courier"}}})
    };
    json!({
        "format": 1,
        "map": {"id": "street", "revision": 1, "bounds": {"min": [0, 0, 0], "max": [30, 10, 10]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 10}]},
        "geometry": [], "terrain": [], "entities": [courier("ann", 5), courier("bo", 15)], "zones": [],
    })
}

/// The ruleset's features, as its author wrote them.
fn features() -> serde_json::Map<String, J> {
    let options = sylvia_base::yaml::Options::default();
    let source = sylvia_base::yaml::load(SOURCE, options).expect("the source reads").to_json().unwrap();
    source["character_features"]["features"].as_object().unwrap().clone()
}

/// Whether a feature is used on somebody the player chooses on the map.
fn aimed(feature: &str) -> bool {
    features()[feature]["use"].get("chosen").is_some()
}

fn source(feature: &str) -> J {
    let (surface, control) = if aimed(feature) { (MAP, AIM) } else { (PANEL, USE) };
    json!({"kind": "panel", "surface_id": surface, "action_id": format!("{control}.{feature}")})
}

/// The courier chosen to use a feature, the other one as whom it is used on, and the picks.
fn selection(courier: &str, feature: &str, picks: &J) -> J {
    let mut selection = json!({"actor": courier});
    if aimed(feature) {
        selection["target"] = json!(if courier == "ann" { "bo" } else { "ann" });
        selection["map_revision"] = json!(1);
    }
    if !picks.is_null() {
        selection["choices"] = picks.clone();
    }
    selection
}

/// The first value of each thing a control asks the player to pick; null when it asks nothing.
fn first_picks(option: &J) -> J {
    let first = |(input, choice): (&String, &J)| {
        let value =
            if choice["range"].is_object() { &choice["range"]["min"] } else { &choice["values"][0]["value"] };
        (input.clone(), value.clone())
    };
    option["choices"].as_object().map_or(J::Null, |choices| choices.iter().map(first).collect())
}

fn step(courier: &str, feature: &str) -> J {
    json!({"source": source(feature), "selection": selection(courier, feature, &J::Null)})
}

/// The features of the ruleset that can be used: each id with its label and text, in its order.
fn used() -> Vec<(String, String, String)> {
    features()
        .iter()
        .filter(|(_, feature)| feature.get("use").is_some())
        .map(|(id, feature)| {
            let text = |key: &str| feature[key].as_str().unwrap().to_owned();
            (id.clone(), text("label"), text("text"))
        })
        .collect()
}

fn nothing_bundled() -> Arc<BundledPackages> {
    let mut sources = BundledSources::from_repository_root(Path::new("no-such-folder"));
    sources.riichi_archive = Path::new("no-such-archive").to_owned();
    Arc::new(BundledPackages::new(sources))
}

fn run(play: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(play);
}

fn labels(options: &[J]) -> Vec<&str> {
    options.iter().map(|option| option["label"].as_str().unwrap()).collect()
}

#[test]
fn each_feature_has_its_own_control_and_only_who_has_it_is_offered_it() {
    run(async {
        let post = Post::new("features-offered").await;
        assert_eq!(
            labels(&post.offered("ann", &json!([])).await),
            ["Flare", "Hooded Lamp", "Moth Shape", "Shine a Light"]
        );
        assert_eq!(
            labels(&post.offered("bo", &json!([])).await),
            ["Quick Step", "Deep Breath", "Dash", "Share Oil"]
        );
        // The panels themselves have every one, with its own words, and not the control for them all:
        // the map those that are used on somebody chosen there, the couriers' panel the others.
        let panels = J::from(campaign_panels(&post.store, CAMPAIGN, None).await.unwrap());
        for (panel, control, others) in [(PANEL, USE, 1), (MAP, AIM, 0)] {
            let panel =
                panels["surfaces"].as_array().unwrap().iter().find(|item| item["id"] == panel).unwrap();
            let shown: Vec<(String, String, String)> = panel["actions"].as_array().unwrap()[others..]
                .iter()
                .map(|action| {
                    let text = |key: &str| action[key].as_str().unwrap().to_owned();
                    assert_eq!(action["id"], format!("{control}.{}", text("feature")));
                    (text("feature"), text("label"), text("text"))
                })
                .collect();
            let mut used = used();
            used.retain(|(feature, ..)| aimed(feature) == (control == AIM));
            assert_eq!(shown, used);
        }
    });
}

#[test]
fn every_feature_is_used_by_its_control_and_what_it_leaves_is_there_after_reopening() {
    run(async {
        for (feature, label, _) in used() {
            let mut post = Post::new(&format!("feature-{feature}")).await;
            let (mut whose, mut others, mut picks) = (Vec::new(), Vec::new(), J::Null);
            for courier in ["ann", "bo"] {
                let offered = post.offered(courier, &json!([])).await;
                if let Some(option) = offered.iter().find(|option| option["label"] == label.as_str()) {
                    assert_eq!(option["available"], true, "{option:#}");
                    picks = first_picks(option);
                    whose.push(courier);
                } else {
                    others.push(courier);
                }
            }
            assert!(!whose.is_empty(), "somebody at the post has {feature}");
            for courier in others {
                let refused = post.press_with(courier, &feature, picks.clone()).await.unwrap_err();
                assert_eq!(refused, format!("You don't have {label}."));
            }
            for courier in whose {
                let before = post.couriers().await;
                post.press(courier, &feature).await.unwrap_or_else(|reason| panic!("{feature}: {reason}"));
                let after = post.couriers().await;
                assert_ne!(before, after, "{feature} leaves something");
                let answers = post.offered(courier, &json!([])).await;
                post.reopen().await;
                assert_eq!(post.couriers().await, after, "{feature}");
                assert_eq!(post.offered(courier, &json!([])).await, answers, "{feature}");
            }
        }
    });
}

#[test]
fn a_feature_that_needs_a_pick_asks_for_it_on_its_button() {
    run(async {
        let mut post = Post::new("features-picks").await;
        let offered = post.offered("bo", &json!([])).await;
        let share = offered.iter().find(|option| option["label"] == "Share Oil").unwrap();
        let oil = post.courier("bo").await["oil"].clone();
        let streets: Vec<&str> = share["choices"]["street"]["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|street| street["label"].as_str().unwrap())
            .collect();
        assert_eq!(streets, ["The mill", "The quay"]);
        assert_eq!(share["choices"]["measures"]["range"], json!({"min": 1, "max": oil}));
        let refused = post.press_with("bo", "share_oil", json!({"street": "quay"})).await;
        assert_eq!(refused.unwrap_err(), "Choose the measures first.");
        let refused = post.press_with("bo", "share_oil", json!({"street": "attic", "measures": 1})).await;
        assert_eq!(refused.unwrap_err(), "That pick isn't one of the choices now");
        post.press_with("bo", "share_oil", json!({"street": "quay", "measures": 1})).await.unwrap();
        post.reopen().await;
        assert_eq!(post.courier("bo").await["oil"], json!(oil.as_i64().unwrap() - 1));
    });
}

#[test]
fn a_feature_used_on_somebody_works_on_whoever_is_chosen_on_the_map() {
    run(async {
        let mut post = Post::new("features-aimed").await;
        let mut oneself = selection("ann", "shine", &J::Null);
        oneself["target"] = json!("ann");
        assert_eq!(post.press_as("shine", oneself).await.unwrap_err(), "You can't dazzle yourself.");
        post.press("ann", "shine").await.unwrap();
        post.reopen().await;
        let row = post.courier("bo").await["features_in_effect"][0].clone();
        assert_eq!((&row["feature"], &row["from"]), (&json!("dazzled"), &json!("ann")));
        assert!(post.courier("ann").await.get("features_in_effect").is_none());
    });
}

#[test]
fn a_spent_feature_is_off_with_the_reason_until_its_period_begins() {
    run(async {
        let mut post = Post::new("features-spent").await;
        let spent = "Quick Step is spent. It comes back at the next bell.";
        post.press("bo", "quick_step").await.unwrap();
        post.reopen().await;
        let offered = post.offered("bo", &json!([])).await;
        assert_eq!((&offered[0]["available"], &offered[0]["reason"]), (&json!(false), &json!(spent)));
        assert_eq!(post.press("bo", "quick_step").await.unwrap_err(), spent);
        post.call("pass_time", json!({"courier": "bo", "bell": true})).await;
        assert_eq!(post.offered("bo", &json!([])).await[0]["available"], true);
        post.press("bo", "quick_step").await.unwrap();
    });
}

#[test]
fn a_feature_already_queued_counts_as_used() {
    run(async {
        let post = Post::new("features-queued").await;
        let answer = async |courier: &str, feature: &str, queued: J| {
            let offered = post.offered(courier, &queued).await;
            let listed =
                offered.iter().find(|option| option["action"] == source(feature)["action_id"]).unwrap();
            // The check on the press says the same.
            let request = json!([step(courier, feature)]);
            let revision = post.revision().await;
            let checked = player_action_availability(&post.store, CAMPAIGN, revision, &request, &queued);
            assert_eq!(checked.await.unwrap()["results"][0]["reason"], listed["reason"], "{feature}");
            listed["reason"].clone()
        };
        let lamp = || step("ann", "hooded_lamp");
        assert_eq!(answer("ann", "hooded_lamp", json!([lamp()])).await, J::Null);
        assert_eq!(
            answer("ann", "hooded_lamp", json!([lamp(), lamp()])).await,
            "After the steps already queued: Every use of Hooded Lamp is spent. They come back when the next night \
             falls."
        );
        // A measure of oil burnt by one flare isn't there for a second.
        assert_ne!(answer("ann", "flare", json!([step("ann", "flare")])).await, J::Null);
        // Another feature, and another courier's, are as they were.
        assert_eq!(answer("ann", "flare", json!([lamp(), lamp()])).await, J::Null);
        assert_eq!(answer("bo", "quick_step", json!([lamp(), lamp()])).await, J::Null);
    });
}

/// A control may be for whoever has a feature that makes a change, whichever feature that is and whether
/// or not it speaks now.
#[test]
fn a_control_may_be_for_who_has_a_feature_that_makes_a_change() {
    run(async {
        let everyone = "    granted_when: 'true'\n";
        assert_eq!(SOURCE.matches(everyone).count(), 1);
        let mut climbs = Vec::new();
        for change in ["oil", "bonus", "least"] {
            let asks = format!("    granted_when: {{answers: {{errand_roll: {change}}}}}\n");
            let mut post = Post::of(&format!("answers-{change}"), &SOURCE.replace(everyone, &asks)).await;
            for courier in ["ann", "bo"] {
                let listed = post.options(courier, &json!([])).await;
                climbs.push(listed.iter().any(|option| option["action"] == "climb"));
            }
            let whose = climbs[climbs.len() - 2..].to_vec();
            post.reopen().await;
            for (courier, has) in ["ann", "bo"].into_iter().zip(whose) {
                let listed = post.options(courier, &json!([])).await;
                assert_eq!(
                    listed.iter().any(|option| option["action"] == "climb"),
                    has,
                    "{change}, {courier}"
                );
            }
        }
        // oil: Bo's Dash. bonus: Ann's Night Eyes and Bo's Light Feet. least: Bo's Deep Breath.
        assert_eq!(climbs, [false, true, true, true, false, true]);
    });
}

/// A feature's control may stand in for an older one: it names that one on a panel that has it, and no
/// other feature's control does.
#[test]
fn a_features_control_names_the_older_one_it_stands_in_for() {
    run(async {
        let older = "  actions:\n  - id: climb\n";
        let lamp = "      use:\n        limit: {times: 1 + level // 3, per: night}\n";
        assert_eq!((SOURCE.matches(older).count(), SOURCE.matches(lamp).count()), (1, 1));
        let words = "  actions:\n  - {id: lamps, label: Lamps, say: I light my lamp.}\n  - id: climb\n";
        let named = lamp.replace("      use:\n", "      use:\n        replaces: lamps\n");
        let source = SOURCE.replace(older, words).replace(lamp, &named);
        let mut post = Post::of("features-replace", &source).await;
        let naming = async |post: &Post| -> Vec<(J, J)> {
            let panels = J::from(campaign_panels(&post.store, CAMPAIGN, None).await.unwrap());
            let panel =
                panels["surfaces"].as_array().unwrap().iter().find(|item| item["id"] == PANEL).unwrap();
            let actions = panel["actions"].as_array().unwrap();
            assert!(actions.iter().any(|action| action["id"] == "lamps"), "the older one is still there");
            let named = actions.iter().filter(|action| action.get("replaces").is_some());
            named.map(|action| (action["id"].clone(), action["replaces"].clone())).collect()
        };
        assert_eq!(naming(&post).await, [(json!("use.hooded_lamp"), json!("lamps"))]);
        // Ann has the feature, so she is offered its button alone; Bo hasn't, and keeps the older one.
        let either = async |post: &Post, courier: &str| -> Vec<J> {
            let listed = post.options(courier, &json!([])).await;
            let ids = listed.into_iter().map(|option| option["action"].clone());
            ids.filter(|id| *id == "lamps" || *id == "use.hooded_lamp").collect()
        };
        assert_eq!(either(&post, "ann").await, ["use.hooded_lamp"]);
        assert_eq!(either(&post, "bo").await, ["lamps"]);
        post.press("ann", "hooded_lamp").await.unwrap();
        post.reopen().await;
        assert_eq!(naming(&post).await, [(json!("use.hooded_lamp"), json!("lamps"))]);
        // Spent or not, the working button stays in the older one's place.
        assert_eq!(either(&post, "ann").await, ["use.hooded_lamp"]);
    });
}
