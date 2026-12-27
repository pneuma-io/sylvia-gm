//! A fight played in the page shows what the desktop app shows for the same choices.
//!
//! `tests/lab_play.cjs` plays whole fights in a browser and writes each down: every call the page's
//! engine answered, in order, with its reply. Here the same calls go to the desktop app's own
//! dispatch, on a copy of the same saved fight with the same dice, and every reply is compared
//! whole. The desktop's Game Master is the app's real session loop on a model that makes the
//! fight's own calls, so the enemy's turns are saved and shown by the app's own path.
//!
//! `cargo xtask lab` and the browser come first, so `docs/rust-port/check.sh`'s `lab` part runs
//! this, with `LAB_PAGE` (the built page) and `LAB_PLAYS` (the written plays).

#![cfg(not(target_family = "wasm"))]

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use sylvia_agent::session_loop::campaign::CampaignSessionLoop;
use sylvia_app::authority::snapshots::campaign_head;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::hash::sha256_hex;
use sylvia_base::json::{dumps, Dump};
use sylvia_base::testing::json_difference;
use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_domain::authority::LifecycleState;
use sylvia_domain::model_capability::{model_guidance_payload, ModelCapabilityRegistry};
use sylvia_domain::session::SessionRecord;
use sylvia_engine::dice::{install_roll_source, RollSource};
use sylvia_engine::dice_stream::DiceStream;
use sylvia_lab::fight::Fight;
use sylvia_lab::{Lab, OWNER};
use sylvia_owner::dispatch::{dispatch, DispatchContext, Failure};
use sylvia_owner::leases::{monotonic, Leases, DEFAULT_DISCONNECT_GRACE_SECONDS};
use sylvia_owner::method::Method;
use sylvia_owner::owner_reads::OwnerReads;
use sylvia_owner::services::ProviderResolver;
use sylvia_provider::provider::Provider;
use sylvia_provider::types::{ModelInfo, ProviderResponse, ProviderStreamChunk};
use sylvia_provider::{BoxFuture, ChunkStream, ProviderRequest, ProviderResult};
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};
use tokio::sync::{mpsc, Semaphore};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The dice a fight is played with are the program's, so one test plays at a time.
fn the_dice() -> MutexGuard<'static, ()> {
    static DICE: Mutex<()> = Mutex::new(());
    DICE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn from_environment(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var_os(name).unwrap_or_else(|| panic!("{name} is needed: see check.sh's lab part")),
    )
}

/// One fight a browser played.
struct Play {
    name: String,
    dice: i64,
    calls: Vec<Json>,
}

/// The fights the browser played, by name, each read as it is asked for: they are large.
fn plays() -> impl Iterator<Item = Play> {
    let folder = from_environment("LAB_PLAYS");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "json"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no plays in {}", folder.display());
    paths.into_iter().map(|path| {
        let mut play: Json = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let Json::Array(mut calls) = play["calls"].take() else { panic!("{}: no calls", path.display()) };
        // How the worker starts the engine; each test opens the fight itself.
        calls.retain(|call| call["method"] != "open" && call["method"] != "rules");
        for call in &mut calls {
            call["reply"] = serde_json::from_str(call["reply"].as_str().unwrap()).unwrap();
        }
        Play {
            name: path.file_stem().unwrap().to_string_lossy().into_owned(),
            dice: play["dice"].as_i64().unwrap(),
            calls,
        }
    })
}

/// One of the built page's files, by its name in the manifest, opened as the worker opens it.
fn page_file(name: &str) -> Vec<u8> {
    let page = from_environment("LAB_PAGE");
    let manifest: Json = serde_json::from_slice(&std::fs::read(page.join("lab.json")).unwrap()).unwrap();
    let file = manifest["files"].as_array().unwrap().iter().find(|file| file["name"] == name).unwrap();
    let bytes = std::fs::read(page.join(file["url"].as_str().unwrap())).unwrap();
    if file["packed"] != true {
        return bytes;
    }
    let mut opened = Vec::new();
    GzDecoder::new(&bytes[..]).read_to_end(&mut opened).unwrap();
    opened
}

/// A folder of this test's own, removed at the end.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("sylvia-lab-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What only the desktop's replies hold: the settings and rating of the model its Game Master runs
/// on, how far that model has got, and a count of the session's records, which includes the model's.
const MODEL_STATE: [&str; 6] = [
    "activity_progress",
    "model_guidance",
    "model_state",
    "reasoning_state",
    "session_activity_ordinal",
    "speed_state",
];

/// The records the desktop keeps of its Game Master's work with a model, by kind. The Lab has no
/// model, so its session has none of them but the one that hands the story back to the player, which
/// each names after its own reply; the page's `whats_next`, compared with the rest, is read from it.
const MODEL_RECORDS: [&str; 10] = [
    "gm_system_contract",
    "gm_turn_activity",
    "gm_wire_journal",
    "mechanics_activity",
    "provider_held_narration",
    "provider_mechanics_action_contract",
    "provider_player_turn_step",
    "provider_story_goes_back",
    "provider_tool_calls",
    "provider_tool_results",
];

/// A reply without what differs between any two runs of one program (when things were saved, and
/// the names made up for the enemy's actions) and without [`MODEL_STATE`].
fn comparable(reply: &Json) -> Json {
    match reply {
        Json::Object(fields) => Json::Object(
            fields
                .iter()
                .filter(|(name, _)| !name.ends_with("_at") && !MODEL_STATE.contains(&name.as_str()))
                .map(|(name, value)| (name.clone(), comparable(value)))
                .collect(),
        ),
        Json::Array(items) => Json::Array(items.iter().map(comparable).collect()),
        Json::String(text) if is_enemy_action(text) => "an enemy's action".into(),
        other => other.clone(),
    }
}

/// The app names a Game Master's action `action-` and 32 hexadecimal digits; the Lab, its response's
/// `attempt-` name and the call's number.
fn is_enemy_action(text: &str) -> bool {
    let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-');
    let app = text.strip_prefix("action-").is_some_and(|name| name.len() == 32 && digits(name));
    let lab = text.strip_prefix("attempt-").is_some_and(|name| name.len() > 36 && digits(name));
    app || lab
}

/// What only a control that may be used now has, or that says whether it may: none may while the
/// desktop's Game Master answers.
const OFFERS: [&str; 6] =
    ["available", "closed", "direct_actions_available", "map_preview", "preview", "reason"];

/// The page's reads of what is offered now: the panels, and the answer for every control on them.
const OFFER_READS: [&str; 3] = ["campaign_panels", "player_action_availability", "player_options"];

/// What an answer about one control has only when the control may be used now. In the panels the
/// same name is what the ruleset declares, which both have always, so there it stays.
const ANSWERED: [&str; 1] = ["cost"];

/// Panels and controls without their [`OFFERS`] and without `also`.
fn unoffered(reply: &Json, also: &[&str]) -> Json {
    match reply {
        Json::Object(fields) => Json::Object(
            fields
                .iter()
                .filter(|(name, _)| !OFFERS.contains(&name.as_str()) && !also.contains(&name.as_str()))
                .map(|(name, value)| (name.clone(), unoffered(value, also)))
                .collect(),
        ),
        Json::Array(items) => Json::Array(items.iter().map(|item| unoffered(item, also)).collect()),
        other => other.clone(),
    }
}

/// The session's messages without [`MODEL_RECORDS`], without what a result copies from them (its
/// `activity`) and without the numbers that count them.
fn messages(reply: &Json) -> Vec<Json> {
    let kept = |message: &&Json| {
        message["kind"] != "evidence"
            || !message["content"]["kind"].as_str().is_some_and(|kind| MODEL_RECORDS.contains(&kind))
    };
    let mut messages: Vec<Json> =
        reply["result"]["messages"].as_array().into_iter().flatten().filter(kept).map(comparable).collect();
    for message in &mut messages {
        message.as_object_mut().unwrap().remove("sequence");
        if message["kind"] == "canonical_reference" {
            message["content"].as_object_mut().unwrap().remove("activity");
        }
    }
    messages
}

/// How a page of the session's story differs. The desktop's `whole` story has the page's messages in
/// the same order with nothing between them, and the newest page ends where the story does.
fn history_difference(newest: bool, lab: &Json, desktop: &Json, whole: &[Json]) -> Option<String> {
    let rest = |reply: &Json| {
        let mut rest = comparable(reply);
        for counted in ["messages", "latest_sequence", "latest_user_sequence", "next_before_sequence"] {
            rest["result"].as_object_mut()?.remove(counted);
        }
        Some(rest)
    };
    let page = messages(lab);
    let start = whole.iter().position(|message| message["message_id"] == page[0]["message_id"]);
    let Some(start) = start else { return Some(format!("the desktop has no {}", page[0])) };
    let end = if newest { whole.len() } else { whole.len().min(start + page.len()) };
    json_difference(&Json::from(page), &Json::from(whole[start..end].to_vec()))
        .or_else(|| json_difference(&rest(lab)?, &rest(desktop)?))
}

/// The page's engine is the native program's: the same fight, dice and calls give the same replies.
#[test]
#[ignore = "needs the built page and the browser's plays: check.sh's lab part"]
fn the_page_answers_as_the_native_program_does() {
    let _one_at_a_time = the_dice();
    let mut different = Vec::new();
    for play in plays() {
        let scratch = Scratch::new(&format!("native-{}", play.name));
        let saved = scratch.0.join("fight.sqlite3");
        std::fs::write(&saved, page_file("saved")).unwrap();
        let fight = Fight::read(&page_file("fight")).unwrap();
        let mut lab = Lab::open(&saved, fight, &scratch.0, Some(i128::from(play.dice))).unwrap();
        lab.use_rules(&page_file("rules")).unwrap();
        for (index, call) in play.calls.iter().enumerate() {
            let method = call["method"].as_str().unwrap();
            // The counters and the process they count in are each program's own.
            if method == "display_changes" {
                continue;
            }
            let reply = lab.call(method, &call["params"]);
            if let Some(difference) = json_difference(&comparable(&reply), &comparable(&call["reply"])) {
                different.push(format!("{} call {index}, {method}: {difference}", play.name));
                break;
            }
        }
    }
    assert!(different.is_empty(), "{}", different.join("\n"));
}

struct Seeded(DiceStream);

impl RollSource for Seeded {
    fn randint(&mut self, a: i128, b: i128) -> sylvia_engine::error::EngineResult<i128> {
        self.0.randint(a, b)
    }
}

/// The desktop's model: it asks for the call the fight's rules choose, then ends its reply. It
/// waits for `go` before each, so the test reads what the page read between two of them.
struct FightModel {
    fight: Fight,
    store: StoreHandle,
    model: ModelInfo,
    asked: mpsc::UnboundedSender<()>,
    go: Arc<Semaphore>,
    /// The revision last answered, and which of the rules' calls for it comes next.
    last: Mutex<(i64, usize)>,
    made: AtomicUsize,
    answered: AtomicUsize,
}

impl FightModel {
    async fn answer(&self, request: &ProviderRequest) -> Vec<ProviderResult<ProviderStreamChunk>> {
        let campaign = self.campaign().await;
        let head = campaign_head(&self.store, &campaign).await.unwrap();
        let answer = request.messages.iter().rev().find(|message| message["role"] == "tool");
        let said = answer.and_then(|answer| answer["content"].as_str()).unwrap_or_default();
        // A refusal changes nothing. A call that failed inside the Ruleset is saved as failed.
        let again =
            self.last.lock().unwrap().0 == head.state.revision || said.contains("tool_execution_failed");
        if !again {
            let _ = self.asked.send(());
            self.go.acquire().await.unwrap().forget();
        }
        let index = {
            let mut last = self.last.lock().unwrap();
            // The app answers a tool's first use with its definition when the model hasn't read it, as
            // a model must: the same call again. Any other answer is a refusal: the next call.
            let defined = said.contains(sylvia_agent::tool_loader::UNREAD_CODE);
            *last = (head.state.revision, if again { last.1 + usize::from(!defined) } else { 0 });
            last.1
        };
        let state = head.state.state;
        let calls = self.fight.at(&state).next_calls();
        if calls.is_empty() {
            // As a real one ends its reply: the closing words with nothing to add to its notes.
            let answered = self.answered.fetch_add(1, Ordering::Relaxed);
            return self.call(
                "update_campaign_file",
                &json!({
                    "state_change": "unchanged",
                    "state_change_summary": "Nothing to keep.",
                    "revised_player_facing_response":
                        [{"kind": "narration", "text": self.fight.at(&state).closing(answered)}],
                }),
            );
        }
        let call = calls.get(index).unwrap_or_else(|| {
            panic!(
                "the app took none of the fight's calls at revision {}: {:?}",
                head.state.revision,
                request.messages.last()
            )
        });
        self.call(&call.tool, &call.parameters)
    }

    fn call(&self, tool: &str, parameters: &Json) -> Vec<ProviderResult<ProviderStreamChunk>> {
        let made = self.made.fetch_add(1, Ordering::Relaxed);
        vec![
            Ok(ProviderStreamChunk::tool_call(json!({
                "index": 0,
                "id": format!("call-{made}"),
                "type": "function",
                "function": {"name": tool, "arguments": parameters.to_string()},
            }))),
            Ok(ProviderStreamChunk::finish("tool_calls")),
        ]
    }

    async fn campaign(&self) -> String {
        self.store.call(|store| store.campaign_index_entries()).await.unwrap()[0].campaign_id.clone()
    }
}

struct FightProvider(Arc<FightModel>);

impl Provider for FightProvider {
    fn model_info(&self) -> Option<&ModelInfo> {
        Some(&self.0.model)
    }

    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        unreachable!("a fight is too short to compact")
    }

    fn generate_stream(&self, request: ProviderRequest) -> ChunkStream<'_> {
        use futures_util::StreamExt as _;
        let model = Arc::clone(&self.0);
        Box::pin(
            futures_util::stream::once(
                async move { futures_util::stream::iter(model.answer(&request).await) },
            )
            .flatten(),
        )
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

struct Resolver(Arc<FightModel>);

impl ProviderResolver for Resolver {
    fn resolve<'a>(&'a self, _: &'a SessionRecord) -> BoxFuture<'a, CodedResult<Arc<dyn Provider>>> {
        let provider: Arc<dyn Provider> = Arc::new(FightProvider(Arc::clone(&self.0)));
        Box::pin(async move { Ok(provider) })
    }

    fn model_choices(&self) -> BoxFuture<'_, CodedResult<Vec<Json>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn reload(&self) -> BoxFuture<'_, CodedResult<()>> {
        Box::pin(async { Ok(()) })
    }
}

/// The desktop's Game Master answers only a campaign that came from the Builder with a plan. A fight
/// has none, and no reply shows its text, so the desktop's copy is given the two records it looks for. They
/// go in once the store has opened the campaign: opening checks that each plan made a revision, and
/// two more revisions would make every reply differ from the page's.
fn with_a_plan(saved: &Path) {
    let dump = |value: &Json| dumps(value, Dump::CANONICAL);
    let database = rusqlite::Connection::open(saved).unwrap();
    let (campaign, session, lock): (String, String, String) = database
        .query_row(
            "SELECT s.campaign_id, s.session_id, l.lock_id FROM agent_sessions s \
             JOIN campaign_locks l ON l.campaign_id = s.campaign_id",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    let turn: String =
        database.query_row("SELECT turn_id FROM turns ORDER BY rowid LIMIT 1", [], |row| row.get(0)).unwrap();
    let suffix = &sha256_hex(campaign.as_bytes())[..24];
    let (plan, handoff) = (format!("campaign-plan-{suffix}"), format!("builder-dm-handoff-{suffix}"));
    let content = dump(&json!({"campaign_plan_markdown": "One fight."}));
    let sha256 = sha256_hex(content.as_bytes());
    let guidance = ModelCapabilityRegistry::empty().assess("fight", None).unwrap();
    let payload = dump(&json!({
        "campaign_id": campaign, "builder_session_id": session, "dm_session_id": session,
        "package_lock_id": lock, "package_candidate_id": null, "plan_id": plan,
        "resulting_campaign_revision": 2, "completed_turn_id": turn,
        "model_guidance": model_guidance_payload(&guidance),
    }));
    database
        .execute(
            "INSERT INTO campaign_plans VALUES (?, ?, ?, ?, ?, ?, ?, 'valid', 'accepted', 1, 1, ?)",
            [&plan, &campaign, &lock, &session, &sha256, &content, &dump(&json!(["fight"])), &sha256],
        )
        .unwrap();
    database
        .execute(
            "INSERT INTO builder_dm_handoffs (handoff_id, campaign_id, payload_sha256, builder_session_id, \
             dm_session_id, package_lock_id, plan_id, plan_revision, plan_content_sha256, expected_revision, \
             resulting_campaign_revision, chronology_ordinal, completed_turn_id, safe_payload_json) \
             VALUES (?, ?, ?, ?, ?, ?, ?, 1, ?, 1, 2, 1, ?, ?)",
            [&handoff, &campaign, &sha256, &session, &session, &lock, &plan, &sha256, &turn, &payload],
        )
        .unwrap();
}

/// The Lab's reply as the desktop gives it: `{"ok", "result"}`, or the error.
async fn desktop_reply(context: &DispatchContext, method: Method, params: &JsonMap) -> Json {
    match dispatch(context, method, params).await {
        Ok(result) => json!({"ok": true, "result": result}),
        Err(Failure::Rejected(error)) => {
            json!({"ok": false, "error": {"code": error.code, "message": error.message}})
        }
        Err(other) => json!({"ok": false, "error": format!("{other:?}")}),
    }
}

/// What the desktop offers, for one of the [`OFFER_READS`]. Between turns the app finishes its reply and
/// sees to its model's history, and nothing is offered while it does. The page reads again after, so a
/// read that differs from the page's `expected` is asked again for as long as that work runs, for 2 s
/// at most. A control that is off for any other reason is off in the reply this gives.
async fn offered_reply(context: &DispatchContext, method: Method, params: &JsonMap, expected: &Json) -> Json {
    let campaign = params["campaign_id"].as_str().unwrap();
    let working = || context.store.lanes().work.count(campaign) != 0;
    let mut tries = 0;
    loop {
        let before = working();
        let found = desktop_reply(context, method, params).await;
        let finishing = before || working();
        if !finishing || tries == 40 || comparable(expected) == comparable(&found) {
            return found;
        }
        tries += 1;
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// Every message of the desktop's session, as [`messages`] gives them.
async fn whole_story(context: &DispatchContext, raw: &Json) -> Vec<Json> {
    let mut story = Vec::new();
    let mut before = Json::Null;
    loop {
        let raw = json!({"sessionId": raw["sessionId"], "beforeSequence": before, "limit": 200});
        let params = sylvia_commands::page_params::page_params("session_history_page", &raw).unwrap();
        let page = desktop_reply(context, Method::SessionHistoryPage, &params).await;
        story.splice(0..0, messages(&page));
        before = page["result"]["next_before_sequence"].clone();
        if before.is_null() {
            return story;
        }
    }
}

/// The desktop app answers every one of the page's calls with the same reply, through a whole
/// fight, and between each two of the enemy's calls.
#[test]
#[ignore = "needs the built page and the browser's plays: check.sh's lab part"]
fn the_desktop_app_shows_the_same_fight() {
    let _one_at_a_time = the_dice();
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let mut different = Vec::new();
    for play in plays() {
        different.extend(runtime.block_on(on_the_desktop(&play)));
    }
    assert!(different.is_empty(), "{}", different.join("\n"));
}

/// The desktop app on a copy of the page's saved fight, in `scratch`.
fn desktop_on(scratch: &Scratch) -> (DispatchContext, StoreThread) {
    let saved = scratch.0.join("authority.sqlite3");
    std::fs::write(&saved, page_file("saved")).unwrap();
    let opened = saved.clone();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&opened, None)).unwrap();
    with_a_plan(&saved);
    // As the owner does when it starts.
    store.narration().set_disconnect_grace(DEFAULT_DISCONNECT_GRACE_SECONDS).unwrap();
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&repository())));
    let mut context = DispatchContext::new(OWNER.into(), scratch.0.clone(), store.clone(), bundled);
    // A page says every two seconds that it still reads the reply, and one nobody reads is stopped.
    // Here the test reads it to its end, however busy the computer is.
    let a_day = 86_400.0;
    let leases = Leases::new(store.clone(), DEFAULT_DISCONNECT_GRACE_SECONDS, a_day, a_day, monotonic());
    let owner = Arc::new(OwnerReads::for_owner(store.clone(), OWNER));
    context.campaign_loop = Arc::new(CampaignSessionLoop::new(owner, leases.loop_hooks()));
    context.leases = leases;
    (context, thread)
}

/// Buttons asked for while a reply finishes are compared once it has. One that is off for another
/// reason, or while a reply never finishes, still differs.
#[test]
#[ignore = "needs the built page and the browser's plays: check.sh's lab part"]
fn the_desktop_app_is_asked_for_its_buttons_again_while_a_reply_finishes() {
    let _one_at_a_time = the_dice();
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let scratch = Scratch::new("desktop-finishing");
        let (context, _thread) = desktop_on(&scratch);
        let name = "player_action_availability";
        // The page's first read of its buttons, before anything is pressed.
        let calls = plays().next().unwrap().calls;
        let asked = calls.into_iter().find(|call| call["method"] == name).expect("a play reads its buttons");
        let params = sylvia_commands::page_params::page_params(name, &asked["params"]).unwrap();
        let method = Method::parse(name).unwrap();
        let expected = &asked["reply"];
        let differs = |found: &Json| json_difference(&comparable(expected), &comparable(found));
        assert_eq!(differs(&desktop_reply(&context, method, &params).await), None, "nothing is running");

        // What a Game Master's reply holds on its campaign until it has finished.
        let campaign = params["campaign_id"].as_str().unwrap();
        let reply = || context.store.lanes().work.begin(campaign, || async { Ok(LifecycleState::Active) });
        let running = reply().await.unwrap();
        let early = desktop_reply(&context, method, &params).await;
        assert!(early.to_string().contains("Sylvia is responding"), "{early}");
        assert!(differs(&early).is_some(), "asked too early, the buttons are off");
        let finishes = async {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            drop(running);
        };
        let (found, ()) = tokio::join!(offered_reply(&context, method, &params, expected), finishes);
        assert_eq!(differs(&found), None, "the comparison waits for the reply to finish");

        let _never_finishes = reply().await.unwrap();
        let found = offered_reply(&context, method, &params, expected).await;
        assert!(differs(&found).is_some(), "buttons that stay off are a difference");
    });
}

async fn on_the_desktop(play: &Play) -> Vec<String> {
    let scratch = Scratch::new(&format!("desktop-{}", play.name));
    let (mut context, thread) = desktop_on(&scratch);
    let (asked, mut asks) = mpsc::unbounded_channel();
    let go = Arc::new(Semaphore::new(0));
    context.providers = Arc::new(Resolver(Arc::new(FightModel {
        fight: Fight::read(&page_file("fight")).unwrap(),
        store: context.store.clone(),
        model: ModelInfo {
            context_window: Some(1_000_000),
            ..ModelInfo::new("fight", "Fight", "Fight", "fight", "byok")
        },
        asked,
        go: Arc::clone(&go),
        last: Mutex::new((-1, 0)),
        made: AtomicUsize::new(0),
        // The fight's own first response came before.
        answered: AtomicUsize::new(1),
    })));
    let _dice = install_roll_source(Box::new(Seeded(DiceStream::from_i128(i128::from(play.dice))))).unwrap();

    let mut different = Vec::new();
    let mut running: Option<tokio::task::JoinHandle<Json>> = None;
    let mut ended = false;
    for (index, call) in play.calls.iter().enumerate() {
        let name = call["method"].as_str().unwrap();
        let raw = &call["params"];
        let expected = &call["reply"];
        let found = match name {
            // The Lab's own calls: the worker's next step, and whether the fight is over.
            "fight_ending" | "display_changes" => continue,
            "submit_session_input" => {
                let params = sylvia_commands::page_params::page_params(name, raw).unwrap();
                let context = context.clone();
                let mut run = tokio::spawn(async move {
                    desktop_reply(&context, Method::SubmitSessionInput, &params).await
                });
                tokio::select! {
                    _ = asks.recv() => running = Some(run),
                    reply = &mut run => different.push(format!("{} call {index}: {}", play.name, reply.unwrap())),
                }
                continue;
            }
            "response_step" => {
                // The Lab stops where the fight ends. The desktop's Game Master would answer that, so
                // its reply waits here and the rest of the play is what each shows then.
                let next = play.calls.get(index + 1);
                if next.is_some_and(|next| {
                    next["method"] == "fight_ending" && !next["reply"]["result"].is_null()
                }) && expected["result"]["running"].is_null()
                {
                    ended = true;
                    continue;
                }
                let Some(mut run) = running.take() else {
                    different.push(format!("{} call {index}: the desktop's reply had ended", play.name));
                    break;
                };
                go.add_permits(1);
                tokio::select! {
                    _ = asks.recv() => { running = Some(run); continue; }
                    // The page reads only whether the reply was interrupted.
                    reply = &mut run => {
                        let mut reply = reply.unwrap();
                        if let Some(result) = reply["result"].as_object_mut() {
                            result.retain(|name, _| name == "interruption");
                        }
                        reply
                    }
                }
            }
            _ => {
                let method = Method::parse(name).unwrap_or_else(|| panic!("the desktop has no {name}"));
                let params = sylvia_commands::page_params::page_params(name, raw).unwrap();
                if !ended && OFFER_READS.contains(&name) {
                    offered_reply(&context, method, &params, expected).await
                } else {
                    desktop_reply(&context, method, &params).await
                }
            }
        };
        let difference = if name == "session_history_page" {
            let whole = whole_story(&context, raw).await;
            history_difference(raw["beforeSequence"].is_null(), expected, &found, &whole)
        } else if ended && OFFER_READS.contains(&name) {
            let also: &[&str] = if name == "campaign_panels" { &[] } else { &ANSWERED };
            json_difference(&unoffered(&comparable(expected), also), &unoffered(&comparable(&found), also))
        } else {
            json_difference(&comparable(expected), &comparable(&found))
        };
        if let Some(difference) = difference {
            different.push(format!("{} call {index}, {name}: Lab, then desktop: {difference}", play.name));
            // The whole reply, beside the play that holds the page's.
            let kept = from_environment("LAB_PLAYS").join(format!("{}-{index}-{name}.desktop", play.name));
            std::fs::write(kept, found.to_string()).unwrap();
            if different.len() == 12 {
                break;
            }
        }
    }
    drop(context);
    drop(thread);
    different
}
