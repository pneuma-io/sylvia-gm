//! What a player does reads as much of the saved campaign after a long time of play as after a
//! short one.
//!
//! One campaign is played through the owner's own commands, as the page sends them, against a
//! model server of the test's own. Everything a player can do is done once early and once again
//! after many more turns, presses, replies and stopped replies, in the same rooms with the same
//! party: only the history is longer. Starting Sylvia and making a new campaign beside it are done
//! too. `sylvia_store::read_meter` counts the rows SQLite gave, the
//! bytes read into memory and SQLite's own steps, so a busy machine changes nothing. The time
//! beside each count is for information only.
//!
//! Every command the page may send is played here or listed in [`NOT_PLAYED`] with the reason, so a
//! new one can't be left out unseen. The count is process-wide, so this file holds one test.

use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::future::Future;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sylvia_agent::builder::ruleset_tests::prepare_campaign;
use sylvia_app::authority::campaign_creation::create_campaign;
use sylvia_app::authority::construction_handoff::{
    admit_campaign_plan, handoff_builder_to_dm, AdmitPlan, HandoffRequest,
};
use sylvia_app::authority::{snapshots, turns};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_base::hash::sha256_hex;
use sylvia_base::Json;
use sylvia_domain::authority::WriterRole;
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::session::{
    BuilderEvidence, EvidenceSourceKind, PlanAcceptanceStatus, PlanValidationOutcome,
};
use sylvia_owner::dispatch::{dispatch, DispatchContext, Failure};
use sylvia_owner::method::Method;
use sylvia_owner::preinstall::preinstall_bundled;
use sylvia_provider::reply::provider_error_reply;
use sylvia_store::campaigns::current_lock_record;
use sylvia_store::read_meter::{self, Steps};
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

const CAMPAIGN: &str = "campaign";
const GM: &str = "gm";

/// The rounds of play before the first count: enough to fill every page of a fixed size.
const EARLY: usize = 12;

/// The rounds between the two counts. One round is a queue of two presses, a press of its own and a
/// message, each with the Game Master's reply; every sixth also stops one reply and fails another.
const MORE: usize = 48;

/// What a count may rise by: lines that follow the length of a number or a name.
const ROWS: u64 = 4;
const BYTES: u64 = 1024;

/// What still reads more of a longer campaign. Each entry goes when its read does.
const STILL_GROWS: &[&str] = &[];

/// The commands the page may send that this test doesn't play, and why.
const NOT_PLAYED: &[(&str, &[&str])] = &[
    (
        "reads settings, models or the libraries, never a campaign",
        &[
            "admin_full_audit_record",
            "admin_full_audit_status",
            "campaign_party_options",
            "character_chat",
            "compare_package_candidates",
            "detect_local_providers",
            "discover_provider_models",
            "inspect_package_candidate",
            "load_desktop_drafts",
            "model_choices",
            "open_provider_setup",
            "package_candidate_text",
            "package_candidates",
            "portrait_image",
            "provider_settings",
            "save_desktop_drafts",
            "saved_lorebook",
            "validate_provider_model",
        ],
    ),
    (
        "changes a setting or the libraries, never a campaign",
        &[
            "delete_reusable_library_entry",
            "remove_provider_settings",
            "save_provider_settings",
            "send_character_chat_message",
            "set_admin_full_audit",
            "set_chat_defaults",
            "set_default_model",
        ],
    ),
    (
        "makes a campaign another way than the two played here",
        &[
            "adopt_proposed_characters",
            "begin_campaign_construction",
            "close_import_review",
            "confirm_character_card_import",
            "confirm_new_campaign",
            "customize_ready_campaign",
            "finalize_campaign_construction",
            "guided_campaign_contribution",
            "one_prompt_build_status",
            "read_import_review",
            "return_guided_creation_subflow",
            "save_import_review_item",
            "save_reusable_campaign_plan",
            "start_guided_creation_subflow",
        ],
    ),
    ("belongs to the opening, before there is any play", &["opening_size", "start_dm_session"]),
    (
        "belongs to a Builder chat",
        &[
            "archive_builder_chat",
            "builder_chat_index",
            "create_builder_chat",
            "delete_builder_chat",
            "disconnect_provider_stream",
            "interrupt_provider_stream",
            "provider_stream_heartbeat",
            "provider_stream_status",
            "reconnect_provider_stream",
            "rename_builder_chat",
            "restore_builder_chat",
            "session_context",
            "start_import_repair",
        ],
    ),
    (
        "works on a whole campaign, once, when the player asks for just that",
        &[
            "adopt_campaign_rules_update",
            "append_campaign_sequel",
            "archive_campaign",
            "campaign_rules_update_options",
            "campaign_sequel_context",
            "preview_campaign_rules_update",
            "preview_campaign_sequel",
            "problem_report",
            "restore_archived_campaign",
            "restore_trashed_campaign",
        ],
    ),
    ("stays in memory", &["cancel_display_load", "record_local_fault"]),
    (
        "needs a model, rules or a scene this campaign hasn't got",
        &[
            "inspect_provider_thinking",
            "resolve_mechanics_choice",
            "set_mechanics_choice_aside",
            "switch_session_model",
            "switch_session_reasoning",
            "switch_session_speed",
        ],
    ),
];

/// A lantern anyone may light, a night's rest, and a walker with a level to take.
const SOURCE: &str = "format: 1
id: example.lantern
version: 1.0.0
label: Lantern walk
publisher: Tests
state_kinds:
  walker:
    type: object
    properties:
      warmth: {type: integer}
mechanic_families:
  light:
    parameters: []
    pre_conditions: []
    effects:
    - increment: {field: state.lit, amount: 1}
    narrative: {success: The lantern burns.}
    metadata: {model_behavior: resolves_player_intent, player_controls: {confirmation: required, response: automatic}}
  sleep:
    parameters: []
    pre_conditions: []
    effects:
    - increment: {field: state.nights, amount: 1}
    - set: {field: state.lit, value: '0'}
    narrative: {success: The night passes.}
    metadata: {model_behavior: resolves_player_intent, player_controls: {confirmation: required, response: automatic}}
  grow:
    parameters:
    - {name: walker, type: entity_id, source: choice, resolve: entity, kind: walker}
    - {name: walker_state, type: entity_id, source: choice, resolve: entity, kind: walker}
    pre_conditions: []
    effects:
    - log: {message: The walker grows.}
    narrative: {}
  next_level:
    parameters:
    - {name: walker, type: entity_id, source: choice, resolve: entity, kind: walker}
    - {name: walker_state, type: entity_id, source: choice, resolve: entity, kind: walker}
    pre_conditions: []
    effects:
    - set: {field: _advancement_options, value: state.offer}
    narrative: {}
public_actions:
- {name: light_lantern, family: light, description: Light the lantern., configure: {},
   capability: example.lantern.play, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
- {name: sleep_the_night, family: sleep, description: Rest until morning., configure: {},
   capability: example.lantern.play, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
- {name: take_a_level, family: grow, description: A walker takes the next level., configure: {},
   capability: example.lantern.play, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
private_mechanics:
- {name: read_next_level, family: next_level, description: What the next level offers., configure: {}}
definitions: {}
participant_artifacts:
- kind: walker
  schema_id: example.lantern.walker.v1
  entity_kind: walker
  schema:
    $id: example.lantern.walker.v1
    type: object
    required: [name, control]
    properties:
      name: {type: string, minLength: 1, maxLength: 32}
      control: {type: string, enum: [player]}
    additionalProperties: false
  entity_state_schema: {type: object, properties: {}, additionalProperties: true}
  initial_state_calculations: []
state_schemas:
- {key: state, schema: {type: object}, references: []}
- {key: entities, schema: {type: object}, references: []}
model_decision_boundary:
  active_actor: {namespace: example.lantern, key: state.walking_now}
  actor_entities: {namespace: example.lantern, key: entities}
  participant_control: {field: control, player_values: [player]}
  default_owner: gm
  advancement:
    options: read_next_level
    intent: take_a_level
    actor_parameter: walker
    actor_state_parameter: walker_state
ui_surfaces:
- id: camp
  capability: example.lantern.play
  renderer: unit_list
  source:
    kind: object
    fields:
      participants: {kind: participants, kinds: [walker]}
      entities: {kind: state, namespace: example.lantern, key: entities}
  actions:
  - {id: light-lantern, label: Light the lantern, intent: light_lantern, params: {}, granted_when: 'true'}
  - {id: sleep, label: Rest until morning, intent: sleep_the_night, params: {}, granted_when: 'true'}
operating_guide: null
";

/// How the model server treats the next requests.
const ANSWERS: usize = 0;
const REFUSES: usize = 1;
const SAYS_NOTHING: usize = 2;

/// A Chat Completions server that answers, refuses, or takes a request and keeps still.
struct ModelServer {
    url: String,
    mood: Arc<AtomicUsize>,
    requests: Arc<AtomicUsize>,
}

impl ModelServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let (mood, requests) = (Arc::new(AtomicUsize::new(ANSWERS)), Arc::new(AtomicUsize::new(0)));
        let (now, asked) = (Arc::clone(&mood), Arc::clone(&requests));
        // Ends with the test's process.
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (now, asked) = (Arc::clone(&now), Arc::clone(&asked));
                std::thread::spawn(move || answer(stream, &now, &asked));
            }
        });
        Self { url, mood, requests }
    }

    fn turns(&self, mood: usize) {
        self.mood.store(mood, Ordering::SeqCst);
    }
}

/// The scene, with the Campaign File's "nothing changed" where the request offers it. What it says
/// depends on the request alone, so the same play makes the same requests.
fn reply(request: &Json, number: usize) -> (Json, &'static str) {
    let scene = format!("The path goes on past marker {number}.");
    let offered = request["tools"].as_array().and_then(|tools| {
        tools
            .iter()
            .filter_map(|tool| tool["function"]["name"].as_str())
            .find(|name| name.ends_with("update_campaign_file"))
    });
    let messages = request["messages"].as_array().map_or(&[][..], Vec::as_slice);
    let answered = messages.last().is_some_and(|message| message["role"] == "tool");
    // A note to the Game Master takes an answer of its own.
    let since = messages.iter().rposition(|message| message["role"] == "assistant").map_or(0, |at| at + 1);
    let noted = messages[since..].iter().any(|message| message.to_string().contains("SYLVIA_PLAYER_TURN"));
    let mut told = vec![json!({"kind": "narration", "text": scene})];
    if noted {
        told.push(json!({"kind": "ooc", "text": "Noted."}));
    }
    match offered {
        Some(name) if !answered => {
            let arguments = json!({"state_change": "unchanged", "state_change_summary": "Nothing changes.",
                "revised_player_facing_response": told});
            let call = json!({"index": 0, "id": format!("call-{number}"), "type": "function",
                "function": {"name": name, "arguments": arguments.to_string()}});
            (json!({"role": "assistant", "tool_calls": [call]}), "tool_calls")
        }
        _ => (json!({"role": "assistant", "content": scene}), "stop"),
    }
}

fn answer(mut stream: TcpStream, mood: &AtomicUsize, asked: &AtomicUsize) {
    let mut raw = Vec::new();
    let mut piece = [0u8; 65_536];
    let (head, body) = loop {
        let Ok(count) = stream.read(&mut piece) else { return };
        if count == 0 {
            return;
        }
        raw.extend_from_slice(&piece[..count]);
        let Some(end) = raw.windows(4).position(|four| four == b"\r\n\r\n") else { continue };
        let head = String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase();
        let length = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .map_or(0, |value| value.trim().parse::<usize>().unwrap());
        if raw.len() >= end + 4 + length {
            break (head, raw[end + 4..end + 4 + length].to_vec());
        }
    };
    let line = head.lines().next().unwrap().trim_end_matches(" http/1.1");
    let (status, kind, text) = if line == "get /v1/models" {
        ("200 OK", "application/json", json!({"data": [{"id": "narrator"}]}).to_string())
    } else if line != "post /v1/chat/completions" {
        ("404 Not Found", "application/json", "{}".to_owned())
    } else {
        let number = asked.fetch_add(1, Ordering::SeqCst);
        match mood.load(Ordering::SeqCst) {
            SAYS_NOTHING => {
                // Until the reply is stopped, which closes the connection.
                let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
                let _ = stream.read(&mut piece);
                return;
            }
            REFUSES => {
                let refusal = json!({"error": {"message": "This model's maximum context length was exceeded.",
                    "type": "invalid_request_error", "param": "messages", "code": "context_length_exceeded"}});
                ("400 Bad Request", "application/json", refusal.to_string())
            }
            _ => {
                let request: Json = serde_json::from_slice(&body).unwrap();
                let (delta, finish) = reply(&request, number);
                let chunk = |delta: Json, finish: Json| {
                    let row = json!({"id": "chat-1", "object": "chat.completion.chunk", "created": 0,
                        "model": "m", "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]});
                    format!("data: {row}\n\n")
                };
                let text = chunk(delta, Json::Null) + &chunk(json!({}), json!(finish)) + "data: [DONE]\n\n";
                ("200 OK", "text/event-stream", text)
            }
        }
    };
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        text.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(text.as_bytes());
}

/// The commands that end with a Game Master's reply.
const REPLIES: &[&str] = &["submit_session_input", "manual_retry_session", "start_dm_session"];

/// What one step read.
struct Cost {
    /// By the store call that opened the connection.
    steps: Steps,
    rows: Steps,
    /// By table.
    bytes: Steps,
    histories: usize,
    chats: usize,
    time: Duration,
}

fn total(counts: &Steps) -> u64 {
    counts.values().sum()
}

/// `step` counted, with the work it leaves behind for a moment.
async fn counted<T>(step: impl Future<Output = T>) -> (T, Cost) {
    read_meter::start();
    let started = Instant::now();
    let answer = step.await;
    let time = started.elapsed();
    settle().await;
    let steps = read_meter::finish();
    let cost = Cost {
        steps,
        rows: read_meter::rows(),
        bytes: read_meter::bytes(),
        histories: read_meter::whole_histories().len(),
        chats: read_meter::whole_chats().len(),
        time,
    };
    (answer, cost)
}

/// Until nothing has opened the database for a while: what a step leaves to a task of its own is
/// counted with it, never with the next.
async fn settle() {
    let mut seen = read_meter::reads().len();
    let mut quiet = 0;
    while quiet < 4 {
        tokio::time::sleep(Duration::from_millis(15)).await;
        let now = read_meter::reads().len();
        quiet = if now == seen { quiet + 1 } else { 0 };
        seen = now;
    }
}

struct Game {
    folder: PathBuf,
    /// While the campaign is open.
    sitting: Option<(Arc<DispatchContext>, StoreThread)>,
    server: ModelServer,
    /// The served model's id.
    model: String,
    /// Numbers the names of messages, attempts, presses and queues.
    named: AtomicUsize,
    /// Each step's cost, in order, while a count is on.
    costs: Mutex<Vec<(String, Cost)>>,
    counting: bool,
    played: Mutex<BTreeSet<String>>,
}

impl Game {
    fn context(&self) -> &Arc<DispatchContext> {
        &self.sitting.as_ref().expect("the campaign is open").0
    }

    async fn open(&mut self) {
        let database = self.folder.join("authority.sqlite3");
        let opened = tokio::task::spawn_blocking(move || {
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None))
        });
        let (store, thread) = opened.await.unwrap().unwrap();
        store.narration().set_disconnect_grace(30.0).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&root)));
        let context = DispatchContext::new("owner-steady".into(), self.folder.clone(), store, bundled);
        self.sitting = Some((Arc::new(context), thread));
    }

    async fn close(&mut self) {
        let (context, thread) = self.sitting.take().expect("the campaign is open");
        drop(context);
        tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    }

    /// A new campaign whose Game Master the test's server answers for, with its opening told.
    async fn begin(&mut self) {
        let settings = json!({"provider_id": "served", "preset_id": "custom", "display_name": "Served",
            "base_url": self.server.url, "credential": "none", "model_id": "narrator",
            "model_name": "Narrator", "context_window": 400_000, "configured_context_window": 400_000,
            "max_output_tokens": 4096, "transport": "chat_completions"});
        call(self.context(), "save_provider_settings", settings).await.unwrap();
        let choices = call(self.context(), "model_choices", json!({})).await.unwrap();
        let model = choices.as_array().unwrap().iter().find(|row| row["provider_id"] == "served").unwrap();
        self.model = model["model_id"].as_str().unwrap().to_owned();
        make_campaign(&self.context().store, "served", &self.model).await;
        // As at the first start: what New Campaign has to offer.
        let bundled = Arc::clone(&self.context().bundled);
        self.context().store.call(move |store| preinstall_bundled(store, &bundled)).await.unwrap();
        let opening = json!({"campaign_id": CAMPAIGN, "session_id": GM, "turn_id": "opening-turn"});
        call(self.context(), "start_dm_session", opening).await.unwrap();
        self.idle(CAMPAIGN).await;
    }

    fn name(&self, what: &str) -> String {
        format!("{what}-{}", self.named.fetch_add(1, Ordering::SeqCst))
    }

    fn keep(&self, step: String, cost: Cost) {
        self.costs.lock().unwrap().push((step, cost));
    }

    /// Until Sylvia is done with what follows a reply: the page offers nothing before that. It
    /// begins a moment after the reply's answer, so only a quiet tenth of a second counts.
    async fn idle(&self, campaign: &str) {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut quiet = 0;
        while quiet < 10 {
            assert!(Instant::now() < deadline, "{campaign} is still at work half a minute after a reply");
            tokio::time::sleep(Duration::from_millis(10)).await;
            quiet = if self.context().store.lanes().work.busy(campaign) { 0 } else { quiet + 1 };
        }
    }

    /// One command of the page's, counted by itself during a count.
    async fn tries(&self, step: &str, method: &str, params: Json) -> Result<Json, String> {
        self.played.lock().unwrap().insert(method.to_owned());
        let asked = async {
            let answer = call(self.context(), method, params).await;
            if REPLIES.contains(&method) {
                self.idle(CAMPAIGN).await;
            }
            answer
        };
        if !self.counting {
            return asked.await;
        }
        let (answer, cost) = counted(asked).await;
        self.keep(format!("{step}: {method}"), cost);
        answer
    }

    async fn does(&self, step: &str, method: &str, params: Json) -> Json {
        self.tries(step, method, params)
            .await
            .unwrap_or_else(|refusal| panic!("{step}: {method} was refused: {refusal}"))
    }

    /// A campaign's row in the list, not counted.
    async fn row_of(&self, campaign: &str) -> Json {
        let index = call(self.context(), "campaign_index", json!({})).await.unwrap();
        let row = index.as_array().unwrap().iter().find(|row| row["campaign_id"] == campaign);
        row.unwrap_or_else(|| panic!("{campaign} is in the list: {index}")).clone()
    }

    async fn row(&self) -> Json {
        self.row_of(CAMPAIGN).await
    }

    async fn revision(&self) -> Json {
        self.row().await["revision"].clone()
    }

    async fn message(&self, extra: Json) -> Json {
        let mut message = json!({"session_id": GM, "turn_id": self.row().await["turn_id"],
            "attempt_id": self.name("attempt"), "message_id": self.name("message"), "user_text": "",
            "ooc_text": null, "allow_public_web": false, "builder_start": false, "player_action_id": null,
            "automatic_response": false, "campaign_ending_choice": null, "redirect_interruption_id": null,
            "discard_interruption": false});
        for (key, value) in extra.as_object().unwrap() {
            message[key] = value.clone();
        }
        message
    }

    async fn says(&self, step: &str, extra: Json) {
        let message = self.message(extra).await;
        self.does(step, "submit_session_input", message).await;
    }

    /// What the page reads when it opens the campaign, and after everything that happens in it.
    /// Gives where the page's story begins.
    async fn reads(&self, step: &str) -> Json {
        self.does(step, "campaign_index", json!({})).await;
        self.does(step, "display_snapshot", json!({"campaign_id": CAMPAIGN})).await;
        let page =
            self.does(step, "session_history_page", json!({"session_id": GM, "before_sequence": null})).await;
        let shown = page["messages"].as_array().unwrap();
        let after = shown.iter().filter_map(|message| message["canonical_sequence"].as_i64()).min();
        let after = Json::from(after.map(|first| first - 1));
        let projection = self
            .does(
                step,
                "player_projection_update",
                json!({"campaign_id": CAMPAIGN, "after_sequence": after, "key": null, "kept_cards": []}),
            )
            .await;
        self.does(
            &format!("{step}, once more"),
            "player_projection_update",
            json!({"campaign_id": CAMPAIGN, "after_sequence": projection["through"], "key": projection["key"],
                "kept_cards": []}),
        )
        .await;
        self.does(step, "campaign_panels", json!({"campaign_id": CAMPAIGN, "after_revision": null})).await;
        self.does(step, "player_options", json!({"campaign_id": CAMPAIGN, "queued": []})).await;
        self.does(step, "action_sequence", json!({"session_id": GM, "sequence_id": null})).await;
        self.does(step, "campaign_portraits", json!({"campaign_id": CAMPAIGN})).await;
        self.does(step, "display_changes", json!({"campaign_id": CAMPAIGN, "session_id": GM})).await;
        after
    }

    /// Two presses queued and run, as the page does it.
    async fn queue(&self, step: &str) -> Json {
        let snapshot = self.does(step, "display_snapshot", json!({"campaign_id": CAMPAIGN})).await;
        let light = |id: &str| json!({"step_id": id, "source": light(), "selection": {}});
        let composed = json!({"campaign_id": CAMPAIGN, "session_id": GM, "sequence_id": self.name("queue"),
            "expected_version": 0, "expected_revision": snapshot["revision"],
            "steps": [light("first"), light("second")]});
        let queue = self.does(step, "compose_action_sequence", composed).await;
        let run = json!({"campaign_id": CAMPAIGN, "session_id": GM, "sequence_id": queue["sequence_id"],
            "expected_version": queue["version"], "confirmation": queue["confirmation"]});
        let done = self.does(step, "execute_action_sequence", run).await;
        assert_eq!(done["status"], "completed", "{done}");
        done["committed_action_ids"].as_array().unwrap().last().unwrap().clone()
    }

    /// One press of its own on the camp's panel.
    async fn press(&self, step: &str, action: &str) -> Json {
        let command = json!({"campaign_id": CAMPAIGN, "surface_id": "camp", "panel_action_id": action,
            "operation_id": self.name("press"), "expected_revision": self.revision().await, "selection": {},
            "session_id": GM});
        let source = json!({"kind": "panel", "surface_id": "camp", "action_id": action});
        let asked = json!({"campaign_id": CAMPAIGN, "expected_revision": command["expected_revision"],
            "requests": [{"source": source, "selection": {}}], "queued": []});
        self.does(step, "player_action_availability", asked).await;
        let preview = self.does(step, "preview_panel_action", command.clone()).await;
        let mut confirmed = command.clone();
        confirmed["confirmation"] = preview["confirmation"].clone();
        let receipt = self.does(step, "execute_panel_action", confirmed).await;
        self.does(step, "panel_action_receipt", command).await;
        receipt["action_id"].clone()
    }

    /// The same press from a card in the story.
    async fn press_a_card(&self, step: &str) -> Json {
        let command = json!({"campaign_id": CAMPAIGN, "session_id": GM, "operation_id": self.name("press"),
            "expected_revision": self.revision().await, "source": light(), "selection": {}});
        let preview = self.does(step, "preview_player_action", command.clone()).await;
        let mut confirmed = command;
        confirmed["confirmation"] = preview["confirmation"].clone();
        self.does(step, "execute_player_action", confirmed).await["action_id"].clone()
    }

    /// The Game Master's answer to a press.
    async fn answer(&self, step: &str, action: Json) {
        self.says(step, json!({"player_action_id": action, "automatic_response": true})).await;
    }

    /// A reply the player stops while the model is still at work. Gives its attempt.
    async fn stop(&self, step: &str) -> String {
        self.server.turns(SAYS_NOTHING);
        let message = self.message(json!({"user_text": "I wait for the fog to lift."})).await;
        let attempt = message["attempt_id"].as_str().unwrap().to_owned();
        let before = self.server.requests.load(Ordering::SeqCst);
        let context = Arc::clone(self.context());
        let played = async {
            let reply = tokio::spawn(async move { call(&context, "submit_session_input", message).await });
            let deadline = Instant::now() + Duration::from_secs(60);
            while self.server.requests.load(Ordering::SeqCst) == before {
                assert!(!reply.is_finished(), "{step}: the reply ended before its first request");
                assert!(Instant::now() < deadline, "{step}: no request reached the model");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            self.keeps_in_touch(&attempt).await;
            let asked = json!({"campaign_id": CAMPAIGN, "attempt_id": attempt});
            call(self.context(), "interrupt_stream", asked).await.unwrap();
            // Stopped: whether that is an answer or a refusal is not this test's to say.
            let _ = reply.await.unwrap();
            self.idle(CAMPAIGN).await;
        };
        self.played.lock().unwrap().extend(["interrupt_stream".to_owned()]);
        if self.counting {
            let ((), cost) = counted(played).await;
            self.keep(format!("{step}: submit_session_input and interrupt_stream"), cost);
        } else {
            played.await;
        }
        self.server.turns(ANSWERS);
        attempt
    }

    /// What the page sends while a reply runs, through a lost connection and back.
    async fn keeps_in_touch(&self, attempt: &str) {
        let about = |extra: Json| {
            let mut asked = json!({"campaign_id": CAMPAIGN, "attempt_id": attempt});
            asked.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            asked
        };
        let sent = |method: &str| self.played.lock().unwrap().insert(method.to_owned());
        sent("stream_heartbeat");
        let beat = call(self.context(), "stream_heartbeat", about(json!({"attachment_generation": null})));
        let generation = beat.await.unwrap()["attachment_generation"].clone();
        assert!(generation.is_i64(), "the reply is running: {generation}");
        sent("narration_attempt_status");
        call(self.context(), "narration_attempt_status", about(json!({}))).await.unwrap();
        let told = json!({"session_id": GM, "message_id": self.name("steer"), "text": "Quietly."});
        sent("steer_session");
        call(self.context(), "steer_session", told).await.unwrap();
        sent("disconnect_stream");
        let left = about(json!({"attachment_generation": generation}));
        call(self.context(), "disconnect_stream", left).await.unwrap();
        let seen =
            snapshots::campaign_head(&self.context().store, CAMPAIGN).await.unwrap().last_event_sequence;
        sent("reconnect_stream");
        let back = about(json!({"acknowledged_sequence": seen, "attachment_generation": generation}));
        call(self.context(), "reconnect_stream", back).await.unwrap();
    }

    /// A reply the model's server refuses. Gives its attempt.
    async fn fail(&self, step: &str) -> String {
        self.server.turns(REFUSES);
        let message = self.message(json!({"user_text": "I follow the markers."})).await;
        let attempt = message["attempt_id"].as_str().unwrap().to_owned();
        self.tries(step, "submit_session_input", message).await.expect_err("the server refuses it");
        self.server.turns(ANSWERS);
        attempt
    }

    async fn interruption(&self, step: &str, attempt: &str) -> Json {
        let asked = json!({"campaign_id": CAMPAIGN, "failed_attempt_id": attempt});
        self.does(step, "retryable_interruption", asked).await["interruption_id"].clone()
    }

    async fn retry(&self, step: &str, attempt: &str) {
        let interruption = self.interruption(step, attempt).await;
        let retry =
            json!({"session_id": GM, "interruption_id": interruption, "retry_id": self.name("retry")});
        self.does(step, "manual_retry_session", retry).await;
    }

    /// New words instead of Retry, with the stopped reply left behind or kept in the story.
    async fn goes_on(&self, step: &str, attempt: &str, discard: bool) {
        let interruption = self.interruption(step, attempt).await;
        self.says(
            step,
            json!({"user_text": "I turn back.", "redirect_interruption_id": interruption,
                "discard_interruption": discard}),
        )
        .await;
    }

    /// New Campaign, from its first question to its start, with one question gone back to.
    async fn new_campaign(&self, step: &str) {
        let catalog = self.does(step, "campaign_creation_catalog", json!({})).await;
        let of =
            |kind: &'static str| catalog.as_array().unwrap().iter().filter(move |item| item["kind"] == kind);
        let asks_nothing_more = |plan: &&Json| {
            plan["starting_party"]["custom_companions"]["minimum"] == 0
                && plan["interview_contribution"].is_null()
        };
        let plan = of("campaign_plan").find(asks_nothing_more).expect("a Plan that asks nothing more");
        let ruleset =
            of("ruleset").find(|item| item["id"] == plan["ruleset"]["id"]).expect("the Plan's Ruleset");
        let chosen = json!({"ruleset_selection": ruleset["selection_id"],
            "setting_id": plan["campaign_setting"]["id"], "plan_id": plan["id"]});
        let party = call(self.context(), "campaign_party_options", chosen.clone()).await.unwrap();
        let player = &party["player_archetypes"][0]["id"];

        let made = json!({"operation_id": self.name("draft"), "display_name": "Beside it",
            "provider_id": "served", "model_id": self.model});
        let draft = self.does(step, "create_guided_campaign_draft", made).await;
        let revision = AtomicUsize::new(0);
        let answer = |of: &'static str, answer: Json| {
            let asked = json!({"operation_id": self.name("answer"), "campaign_id": draft["campaign_id"],
                "builder_session_id": draft["builder_session_id"], "current_step": of, "visible_answer": of,
                "expected_construction_revision": revision.fetch_add(1, Ordering::SeqCst), "answer": answer});
            self.does(step, "advance_guided_campaign_draft", asked)
        };
        answer("ruleset", json!({"candidate_id": chosen["ruleset_selection"]})).await;
        answer("setting", json!({"setting_id": chosen["setting_id"]})).await;
        answer("plan", json!({"plan_id": chosen["plan_id"]})).await;
        answer("name", json!({"display_name": "Beside it"})).await;
        let back = json!({"operation_id": self.name("back"), "campaign_id": draft["campaign_id"],
            "builder_session_id": draft["builder_session_id"], "target_step": "name",
            "expected_construction_revision": revision.fetch_add(1, Ordering::SeqCst)});
        self.does(step, "navigate_guided_campaign_draft", back).await;
        answer("name", json!({"display_name": "Beside it"})).await;
        answer("participants", json!({"archetype_id": player, "companion_ids": []})).await;
        answer("boundaries_preferences", json!({"boundaries": "", "preferences": ""})).await;
        answer("specific_requests", json!({"requests": []})).await;
        let start = json!({"operation_id": self.name("start"), "campaign_id": draft["campaign_id"],
            "builder_session_id": draft["builder_session_id"], "display_name": "Beside it",
            "candidate_id": chosen["ruleset_selection"], "setting_id": chosen["setting_id"],
            "plan_id": chosen["plan_id"], "player_character_id": player, "companion_ids": []});
        self.does(step, "start_guided_campaign", start).await;
        self.delete(step, &draft["campaign_id"], &draft["builder_session_id"]).await;
    }

    /// A campaign that is ready to play.
    async fn ready_campaign(&self, step: &str) {
        let catalog = self.does(step, "ready_campaign_catalog", json!({})).await;
        let ready = &catalog[0];
        let start = json!({"operation_id": self.name("ready"), "template_id": ready["id"],
            "expected_content_sha256": ready["content_sha256"], "display_name": "Beside it",
            "provider_id": "served", "model_id": self.model});
        let started = self.does(step, "start_ready_campaign", start).await;
        self.delete(step, &started["campaign_id"], &started["dm_session_id"]).await;
    }

    /// Trash, then Delete permanently, so that the next count finds the same campaigns.
    async fn delete(&self, step: &str, campaign: &Json, session: &Json) {
        let id = campaign.as_str().unwrap();
        self.idle(id).await;
        // Trash takes a stopped session.
        call(self.context(), "stop_agent_session", json!({"session_id": session})).await.unwrap();
        let trash = json!({"operation_id": self.name("trash"), "campaign_id": id,
            "expected_revision": self.row_of(id).await["revision"], "designated_session_id": session});
        let trashed = self.does(step, "trash_campaign", trash).await;
        let purge = json!({"operation_id": self.name("purge"), "campaign_id": id,
            "expected_revision": trashed["resulting_revision"],
            "confirmation": format!("permanently purge {id}")});
        self.does(step, "purge_campaign", purge).await;
    }

    async fn round(&self, number: usize) {
        let pressed = self.queue("a round").await;
        self.answer("a round", pressed).await;
        let pressed = self.press("a round", "light-lantern").await;
        self.answer("a round", pressed).await;
        self.says("a round", json!({"user_text": format!("I walk to marker {number}.")})).await;
        if number % 6 == 5 {
            let stopped = self.stop("a round").await;
            self.goes_on("a round", &stopped, number % 12 == 5).await;
            let failed = self.fail("a round").await;
            self.retry("a round", &failed).await;
        }
    }

    /// Everything a player can do, once.
    async fn everything(&self) {
        let after = self.reads("the page").await;
        let next = json!({"session_id": GM, "before_sequence": 200, "limit": 50});
        self.does("older messages", "session_history_page", next).await;
        self.does("the page", "player_projection", json!({"campaign_id": CAMPAIGN})).await;
        let page = json!({"campaign_id": CAMPAIGN, "after_sequence": after});
        self.does("the page", "player_projection_page", page).await;
        self.does("the page", "catalog", json!({"campaign_id": CAMPAIGN})).await;
        let pressed = self.queue("a queue of presses").await;
        self.answer("the reply to a queue", pressed).await;
        self.reads("after a reply").await;
        let pressed = self.press("a press", "light-lantern").await;
        self.answer("the reply to a press", pressed).await;
        let pressed = self.press_a_card("a card's button").await;
        self.answer("the reply to a card's button", pressed).await;
        let slept = self.press("a rest", "sleep").await;
        self.answer("the reply to a rest", slept).await;
        self.says("a message", json!({"user_text": "I look around."})).await;
        self.says("a note to the Game Master", json!({"ooc_text": "Shorter, please."})).await;
        let level = json!({"character": "wren", "level": 2, "class_id": "walker", "hp_method": "fixed"});
        self.says("a level-up", json!({"level_up_choice": level})).await;

        let stopped = self.stop("a stopped reply").await;
        self.reads("while a stopped reply waits").await;
        self.retry("Retry after a stop", &stopped).await;
        let stopped = self.stop("a second stopped reply").await;
        self.goes_on("new words after a stop", &stopped, false).await;
        let failed = self.fail("a failed reply").await;
        self.reads("while a failed reply waits").await;
        self.retry("Retry after a failure", &failed).await;
        let failed = self.fail("a second failed reply").await;
        self.goes_on("new words that leave a failure behind", &failed, true).await;

        let renamed = json!({"operation_id": self.name("rename"), "campaign_id": CAMPAIGN,
            "display_name": "The lantern walk", "expected_revision": self.revision().await});
        self.does("a new name", "rename_campaign", renamed).await;
        self.does("Stop Session", "stop_agent_session", json!({"session_id": GM})).await;
        self.reads("a stopped session").await;
        self.does("Resume Session", "resume_agent_session", json!({"session_id": GM})).await;
        self.says("the first message after Resume", json!({"user_text": "I pick up the lantern."})).await;

        self.new_campaign("New Campaign").await;
        self.ready_campaign("a ready campaign").await;
    }

    /// What [`Game::everything`] costs now, step by step.
    async fn count(&mut self) -> Vec<(String, Cost)> {
        self.close().await;
        let ((), cost) = counted(self.open()).await;
        self.keep("Sylvia starts, with its checks of every campaign".into(), cost);
        self.counting = true;
        self.everything().await;
        self.counting = false;
        std::mem::take(&mut *self.costs.lock().unwrap())
    }
}

fn light() -> Json {
    json!({"kind": "panel", "surface_id": "camp", "action_id": "light-lantern"})
}

async fn call(context: &DispatchContext, method: &str, params: Json) -> Result<Json, String> {
    let known = Method::parse(method).unwrap_or_else(|| panic!("no method {method}"));
    let params = params.as_object().unwrap().clone();
    dispatch(context, known, &params).await.map_err(|failure| match failure {
        // The words the player reads.
        Failure::Provider(error) => {
            provider_error_reply(&error, params.get("message_id").and_then(Json::as_str)).message
        }
        other => format!("{other:?}"),
    })
}

/// The walk's campaign, handed from its Builder to its Game Master as any campaign is.
async fn make_campaign(store: &StoreHandle, provider: &str, model: &str) {
    let compiled = compile_ruleset_source(SOURCE.as_bytes()).expect("the ruleset compiles");
    let archive = materialize_package_archive(&[compiled.draft]).expect("it archives").archive;
    let offer = json!({"character": "wren", "name": "Wren", "next_level": 2, "blocked": "", "classes": [
        {"id": "walker", "name": "Walker", "eligible": true, "reason": "", "class_level": 2, "hit_die": 8,
         "hp_fixed": 5}]});
    let scenario = json!({
        "participants": [{"id": "wren", "kind": "walker", "schema_id": "example.lantern.walker.v1",
                          "data": {"name": "Wren", "control": "player"}}],
        "initial_state": [{"key": "state", "value": {"lit": 0, "nights": 0, "offer": offer}},
                          {"key": "entities", "value": {"wren": {"warmth": 3}}}],
    });
    let mut create =
        prepare_campaign(store, &archive, scenario.as_object().unwrap()).await.expect("prepared");
    create.campaign_id = Some(CAMPAIGN.into());
    create.writer = WriterRole::Builder;
    let building = create.turn_id.clone();
    create_campaign(store, &create).await.expect("created");
    let skill = Some("BUILD CAMPAIGN PLAN");
    turns::create_agent_session(
        store,
        CAMPAIGN,
        WriterRole::Builder,
        provider,
        model,
        Some("builder"),
        None,
        skill,
    )
    .await
    .expect("the Builder's chat");

    let content =
        json!({"campaign_plan_markdown": "# The lantern walk\n\nWren walks from marker to marker."});
    let sha256 = sha256_hex(canonical_json_bytes(&content));
    let evidence = BuilderEvidence {
        evidence_id: "evidence".into(),
        source_kind: EvidenceSourceKind::UserProvided,
        content_sha256: sha256.clone(),
        source_locator: None,
        safe_excerpt: "The plan's text.".into(),
        claims: vec!["construction-input".into()],
    };
    store.record_builder_evidence(evidence, "builder").await.expect("the evidence");
    let lock_of = |store: &AuthorityStore| Ok(current_lock_record(&*store.connect()?, CAMPAIGN)?.lock_id);
    let lock = store.call(move |store| lock_of(store)).await.unwrap();
    let candidates = store.call(|store| store.package_candidates()).await.unwrap();
    let suffix = &sha256_hex(CAMPAIGN.as_bytes())[..24];
    let plan = admit_campaign_plan(
        store,
        &AdmitPlan {
            plan_id: &format!("campaign-plan-{suffix}"),
            campaign_id: CAMPAIGN,
            builder_session_id: "builder",
            expected_revision: snapshots::campaign_head(store, CAMPAIGN).await.unwrap().state.revision,
            expected_package_lock_id: &lock,
            content: content.as_object().unwrap(),
            content_sha256: &sha256,
            provenance_evidence_ids: &["evidence".to_owned()],
            validation_outcome: PlanValidationOutcome::Valid,
            acceptance_status: PlanAcceptanceStatus::Accepted,
        },
    )
    .await
    .expect("the plan");
    turns::complete_turn(store, CAMPAIGN, &building).await.unwrap();
    handoff_builder_to_dm(
        store,
        &HandoffRequest {
            handoff_id: &format!("builder-dm-handoff-{suffix}"),
            campaign_id: CAMPAIGN,
            builder_session_id: "builder",
            dm_session_id: GM,
            dm_provider_id: provider,
            dm_model_id: model,
            expected_writer: WriterRole::Builder,
            expected_revision: plan.fields().resulting_campaign_revision,
            expected_package_lock_id: &lock,
            expected_package_candidate_id: Some(candidates[0].candidate_id()),
            plan_id: &plan.fields().plan_id,
            expected_plan_revision: plan.fields().plan_revision,
            expected_plan_content_sha256: &plan.fields().content_sha256,
            completed_turn_id: &building,
        },
    )
    .await
    .expect("the handoff");
    turns::open_turn(store, CAMPAIGN, "opening-turn").await.unwrap();
}

/// What a step reads more of than before, by `part`.
fn more(before: &Steps, after: &Steps) -> String {
    let mut parts: Vec<(u64, String)> = after
        .iter()
        .filter_map(|(part, now)| {
            let was = before.get(part).copied().unwrap_or_default();
            (*now > was).then(|| (now - was, format!("{part} {was} -> {now}")))
        })
        .collect();
    parts.sort_unstable_by(|one, other| other.cmp(one));
    parts.into_iter().take(6).map(|(_, part)| part).collect::<Vec<_>>().join(", ")
}

/// Each step's counts before and after, and the steps that read more of the longer campaign.
fn compare(before: &[(String, Cost)], after: &[(String, Cost)]) -> (String, BTreeMap<String, String>) {
    let names = |costs: &[(String, Cost)]| costs.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();
    assert_eq!(names(before), names(after), "the same is done both times");
    let mut table = String::new();
    let mut grown = BTreeMap::new();
    for ((step, was), (_, now)) in before.iter().zip(after) {
        let (rows, bytes) = ((total(&was.rows), total(&now.rows)), (total(&was.bytes), total(&now.bytes)));
        let steps = (total(&was.steps), total(&now.steps));
        writeln!(
            table,
            "{step} | rows {} -> {} | bytes {} -> {} | steps {} -> {} | whole histories {} -> {} | whole chats \
             {} -> {} | {} ms -> {} ms",
            rows.0, rows.1, bytes.0, bytes.1, steps.0, steps.1, was.histories, now.histories, was.chats,
            now.chats, was.time.as_millis(), now.time.as_millis(),
        )
        .unwrap();
        if rows.1 > rows.0 + ROWS || bytes.1 > bytes.0 + BYTES {
            let what = format!(
                "rows by call: {}\n    bytes by table: {}",
                more(&was.rows, &now.rows),
                more(&was.bytes, &now.bytes)
            );
            grown.insert(step.clone(), what);
        } else if steps.1 > steps.0 + steps.0 / 4 + 200 {
            // A search gives few rows and steps through many. Its allowance is wider, because SQLite
            // steps deeper into a larger table for each row it finds.
            grown.insert(step.clone(), format!("steps by call: {}", more(&was.steps, &now.steps)));
        }
    }
    (table, grown)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_a_player_does_reads_more_of_a_longer_campaign() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("steady-reads");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let mut game = Game {
        folder: folder.clone(),
        sitting: None,
        server: ModelServer::start(),
        model: String::new(),
        named: AtomicUsize::new(0),
        costs: Mutex::default(),
        counting: false,
        played: Mutex::default(),
    };
    game.open().await;
    game.begin().await;
    for number in 0..EARLY {
        game.round(number).await;
    }
    // Once uncounted, so that both counts find the kept package bytes and the caches warm.
    game.everything().await;
    let before = game.count().await;
    let started = Instant::now();
    for number in EARLY..EARLY + MORE {
        game.round(number).await;
    }
    println!("{MORE} more rounds took {:?}", started.elapsed());
    let after = game.count().await;
    game.close().await;
    let _ = std::fs::remove_dir_all(&folder);

    let left_out: BTreeSet<&str> = NOT_PLAYED.iter().flat_map(|(_, methods)| *methods).copied().collect();
    let played = game.played.lock().unwrap().clone();
    let page: BTreeSet<&str> =
        Method::ALL.iter().filter(|method| method.webui()).map(|method| method.name()).collect();
    let unplayed: Vec<&&str> =
        page.iter().filter(|name| !played.contains(**name) && !left_out.contains(**name)).collect();
    assert!(unplayed.is_empty(), "the page may send these: play them here, or say why not: {unplayed:?}");
    let settled: Vec<&&str> =
        left_out.iter().filter(|name| !page.contains(**name) || played.contains(**name)).collect();
    assert!(settled.is_empty(), "these no longer belong in NOT_PLAYED: {settled:?}");

    let (table, mut grown) = compare(&before, &after);
    println!("{table}");
    let known: Vec<&&str> = STILL_GROWS.iter().filter(|step| grown.remove(**step).is_none()).collect();
    let grown: Vec<String> = grown.into_iter().map(|(step, what)| format!("{step}\n    {what}")).collect();
    assert!(grown.is_empty(), "{} steps read more of a longer campaign:\n{}", grown.len(), grown.join("\n"));
    assert!(known.is_empty(), "these read no more now: take them out of STILL_GROWS: {known:?}");
}
