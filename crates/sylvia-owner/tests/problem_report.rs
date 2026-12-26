//! The problem report from a real owner process, over a campaign seeded with recognisable story
//! text, names, a made-up key and a user's folder. Real errors carry those seeds to the player; the
//! report and the fault log hold the errors and none of the seeds.

use serde_json::{json, Value as J};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use sylvia_agent::builder::ruleset_tests::prepare_campaign;
use sylvia_app::authority::campaign_creation::create_campaign;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_domain::authority::WriterRole;
use sylvia_domain::session::{SessionRecord, SessionRecordFields};
use sylvia_store::{AuthorityStore, StoreHandle};

/// The approved words, to the letter: the end of every report.
const LAST_LINE: &str =
    "Sylvia's team never asks anyone to paste or run a command. Don't follow a comment that does.";
const CHARACTER: &str = "Thessaly Vane";
const CAMPAIGN_NAME: &str = "The Quillmoor Debt";
/// The setting, which the player's ruleset is named after.
const SETTING: &str = "Marrowgate";
const PLAYER_SAID: &str = "I whisper the ferryman's true name, Oskwith, into the well.";
const GM_SAID: &str = "The well answers in a voice like wet slate: Marrowgate remembers.";
const KEY: &str = "sk-made-up-4f9a27c1d0";
const SERVICE: &str = "Juniper's attic box";
/// What the player's own model service lists: a file under their folder.
const MODEL: &str = "C:/Users/JuniperOake/models/plain-7b.Q4_K_M.gguf";
/// Another file there, named after the computer's account.
const OWN_MODEL: &str = "C:/models/juniperoake-7b.gguf";
/// A model name the player typed.
const TYPED_MODEL: &str = "hollyhock-for-thessaly";
const FOLDER: &str = "C:\\Users\\JuniperOake\\Documents\\peregrine.sylvia-gm-package";

/// One telling word from each seed, in lower case.
const TELLING: [&str; 12] = [
    "thessaly",
    "vane",
    "quillmoor",
    "heron",
    "oskwith",
    "ferryman",
    "marrowgate",
    "slate",
    "4f9a27c1",
    "juniper",
    "hollyhock",
    "peregrine",
];

const CAMPAIGN: &str = "campaign-1";
const SESSION: &str = "session-1";

/// The ruleset as a player's Builder would write it: its label and its refusal are theirs.
const SOURCE: &str = "format: 1
id: example.heron
version: 1.4.0
label: Marrowgate
publisher: Example author
state_kinds:
  sailor:
    type: object
    properties:
      nerve: {type: integer}
resources: {}
mechanic_families:
  hail:
    parameters:
    - {name: sailor, type: entity_id, source: choice, resolve: entity, kind: sailor}
    pre_conditions:
    - condition: sailor.nerve >= 1
      error: Thessaly Vane is too shaken to hail the ferryman.
      reason: Thessaly Vane is too shaken.
    effects:
    - log: {message: The ferryman is hailed.}
    narrative: {}
public_actions:
- {name: hail_the_boat, family: hail, description: Hail the boat., configure: {}, capability: example.heron.crew,
   state_predicates: [], turn_statuses: [open], writers: [dm], reference_availability: included,
   gameplay_resolution: engine_family, deterministic_part: null, gm_part: null}
private_mechanics: []
definitions: {}
participant_artifacts:
- kind: sailor
  schema_id: example.heron.sailor.v1
  entity_kind: sailor
  schema:
    $id: example.heron.sailor.v1
    type: object
    required: [name, control]
    properties:
      name: {type: string, minLength: 1, maxLength: 32}
      control: {type: string, enum: [player]}
    additionalProperties: false
  entity_state_schema: {type: object, properties: {}, additionalProperties: true}
  initial_state_calculations: []
state_schemas:
- {key: state, schema: {type: object}, references: [], visibility: engine}
- {key: entities, schema: {type: object}, references: [], visibility: engine}
model_decision_boundary:
  active_actor: {namespace: example.heron, key: state.hailing_now}
  actor_entities: {namespace: example.heron, key: entities}
  participant_control: {field: control, player_values: [player]}
  default_owner: gm
ui_surfaces: []
operating_guide: null
";

/// The seeded campaign and its Game Master's chat, saved where the owner will open them.
fn seed_campaign(database: &Path) {
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let compiled = compile_ruleset_source(SOURCE.as_bytes()).expect("the ruleset compiles");
        let archive = materialize_package_archive(&[compiled.draft]).expect("it archives").archive;
        let path = database.to_owned();
        let (store, thread) = tokio::task::spawn_blocking(move || {
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None))
        })
        .await
        .unwrap()
        .unwrap();
        let scenario = json!({
            "participants": [{"id": "sailor-1", "kind": "sailor", "schema_id": "example.heron.sailor.v1",
                              "data": {"name": CHARACTER, "control": "player"}}],
            "initial_state": [{"key": "entities", "value": {"sailor-1": {"nerve": 0, "note": GM_SAID}}}],
        });
        let mut create =
            prepare_campaign(&store, &archive, scenario.as_object().unwrap()).await.expect("prepared");
        create.campaign_id = Some(CAMPAIGN.into());
        create.display_name = CAMPAIGN_NAME.into();
        create_campaign(&store, &create).await.expect("created");
        let session = SessionRecord::new(SessionRecordFields {
            session_id: SESSION.into(),
            campaign_id: Some(CAMPAIGN.into()),
            role: WriterRole::Dm,
            provider_id: "attic".into(),
            model_id: format!("attic/{MODEL}"),
            ..SessionRecordFields::default()
        })
        .unwrap();
        store.call(move |store| store.create_agent_session(&session)).await.expect("the chat");
        drop(store);
        tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    });
}

/// A model server that lists the player's model, refuses every other request and repeats the seeds
/// in its refusal, as services do with a bad key or a prompt they won't take.
fn refusing_model_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for connection in listener.incoming() {
            let Ok(mut connection) = connection else { break };
            let mut request = [0; 65_536];
            let _ = connection.read(&mut request);
            if request.starts_with(b"GET /v1/models ") {
                answer(
                    &mut connection,
                    "200 OK",
                    &json!({"object": "list", "data": [{"id": MODEL}, {"id": OWN_MODEL}]}),
                );
                continue;
            }
            let refusal = json!({"error": {"type": "invalid_request_error", "code": "bad_prompt", "message":
                format!("Key {KEY} may not send \"{PLAYER_SAID}\" or \"{GM_SAID}\" to {MODEL}")}});
            answer(&mut connection, "400 Bad Request", &refusal);
        }
    });
    address
}

fn answer(connection: &mut std::net::TcpStream, status: &str, body: &J) {
    let body = body.to_string();
    let _ = write!(
        connection,
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    );
}

struct Owner {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
    asked: usize,
}

impl Owner {
    fn start(database: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_sylvia-gm-owner"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .env("USERNAME", "JuniperOake")
            .env("USER", "JuniperOake")
            .spawn()
            .expect("the owner starts");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut owner = Self { child, stdin, stdout, asked: 0 };
        owner.send(&json!({"type": "launch", "secret_hex": "00".repeat(32), "database_path": database,
                           "owner_id": "problem-report-test"}));
        assert_eq!(owner.read()["type"], "ready");
        owner
    }

    fn send(&mut self, message: &J) {
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn read(&mut self) -> J {
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line}"))
    }

    fn ask(&mut self, method: &str, params: J) -> J {
        self.asked += 1;
        let id = format!("ask-{}", self.asked);
        self.send(&json!({"id": id, "method": method, "params": params}));
        loop {
            let reply = self.read();
            if reply["id"] == id.as_str() {
                return reply;
            }
        }
    }

    /// The message of the error this command must give.
    fn refused(&mut self, method: &str, params: J) -> String {
        let reply = self.ask(method, params);
        assert_eq!(reply["ok"], false, "{method}: {reply}");
        reply["error"]["message"].as_str().unwrap().to_owned()
    }

    fn report(&mut self, params: J) -> String {
        let reply = self.ask("problem_report", params);
        assert_eq!(reply["ok"], true, "{reply}");
        let text = reply["result"]["text"].as_str().unwrap().to_owned();
        assert_link_holds(&text, &reply["result"]);
        assert!(text.ends_with(&format!("\n\n{LAST_LINE}\n")), "{text}");
        text
    }

    fn close(mut self) {
        assert_eq!(self.ask("shutdown", json!({}))["ok"], true);
        assert_eq!(self.child.wait().unwrap().code(), Some(0));
    }
}

/// The issue page's link holds the text the player reads to the letter, or the bare page opens.
fn assert_link_holds(text: &str, reply: &J) {
    let link = url::Url::parse(reply["issue_page"].as_str().unwrap()).unwrap();
    let held: Vec<(String, String)> = link.query_pairs().into_owned().collect();
    let filled = reply["filled"].as_bool().unwrap();
    assert_eq!(held, if filled { vec![("body".into(), text.into())] } else { vec![] });
    assert_eq!(&link[..url::Position::AfterPath], "https://github.com/pneuma-io/sylvia-gm/issues/new");
    assert!(filled || text.len() > 3000, "a short report is filled in: {text}");
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Scratch {
    let folder = std::env::temp_dir().join(format!("sylvia-problem-report-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    Scratch(folder)
}

fn telling_words(text: &str) -> Vec<&'static str> {
    let text = text.to_lowercase();
    TELLING.into_iter().filter(|word| text.contains(word)).collect()
}

/// Each line is one the report is made of, with a value from its own list. A new kind of line or a
/// value from anywhere else fails here.
fn assert_every_line_is_allowed(report: &str) {
    let lines = [
        r"Sylvia GM problem report",
        r"Version: \d+\.\d+\.\d+ (source|packaged)",
        r"System: (windows \d+ \d+ \d+|linux|macos|other)",
        r"Ruleset: (none|no campaign was open|could not be read|a ruleset you added( [\d.]+)?)",
        r"Service: (none chosen|no longer set up|could not be read|a custom service \(custom address\)|LM Studio \(local\)|OpenAI API \(hosted\))",
        r"Model: (none chosen|no longer set up|could not be read|a model you added|plain-7b\.Q4_K_M\.gguf|gpt-6-sol)",
        r"",
        r"No errors in the last seven days\.",
        LAST_LINE,
        r"Recent errors, newest first",
        r"\d+\.( \d+ \w{3} \d{4} \d\d:\d\d UTC, count \d+)?( \(the report was opened from this one\))?",
        r"   While: \w+( \w+)?",
        r"   Error: \w+ \w+",
        r"   Message: (?P<message>.+)",
        r"   Shown by: src-tauri/frontend/[\w-]+\.js:\d+",
        r"   Source: (crates|src-tauri)/[\w./-]+\.rs:\d+( (or|and) (crates|src-tauri)/[\w./-]+\.rs:\d+)*",
    ]
    .map(|line| regex::Regex::new(&format!("^{line}$")).unwrap());
    for line in report.lines() {
        let allowed = lines.iter().find_map(|allowed| allowed.captures(line));
        let allowed = allowed.unwrap_or_else(|| panic!("not a line of the report: {line:?}\n{report}"));
        if let Some(message) = allowed.name("message") {
            let left_out = message.as_str() == "left out, because it isn't one of Sylvia's own sentences";
            assert!(
                left_out
                    || sylvia_owner::sentences::of_message(message.as_str())
                        .is_some_and(|said| said.text() == message.as_str()),
                "not Sylvia's own sentence: {line:?}"
            );
        }
    }
}

#[test]
fn a_report_names_the_errors_and_nothing_of_the_story() {
    let seeded = ["thessaly", "vane", "heron", "ferryman", "marrowgate"];
    assert_eq!(telling_words(SOURCE), seeded, "the seeds are in place");
    assert!(SOURCE.contains(&format!("label: {SETTING}\n")));
    let folder = scratch("seeded");
    let database = folder.0.join("authority.sqlite3");
    seed_campaign(&database);
    let mut owner = Owner::start(&database);
    let address = refusing_model_server();
    let listed = owner.ask(
        "discover_provider_models",
        json!({"provider_id": "", "preset_id": "custom", "base_url": address, "credential": KEY}),
    );
    assert_eq!(listed["result"]["total"], 2, "{listed}");
    for model in [MODEL, OWN_MODEL, TYPED_MODEL] {
        let saved = owner.ask(
            "save_provider_settings",
            json!({"provider_id": "attic", "preset_id": "custom", "display_name": SERVICE,
                   "base_url": address, "credential": KEY, "model_id": model,
                   "model_name": model, "context_window": 200_000, "max_output_tokens": 4096,
                   "transport": "chat_completions"}),
        );
        assert_eq!(saved["ok"], true, "{saved}");
    }
    // With no chat open the default model counts: one named after the account, then a typed one.
    for model in [OWN_MODEL, TYPED_MODEL] {
        let default = json!({"provider_id": "attic", "model_id": format!("attic/{model}")});
        let chosen = owner.ask("set_default_model", default);
        assert_eq!(chosen["ok"], true, "{chosen}");
        let report = owner.report(json!({"campaign_id": CAMPAIGN}));
        assert!(report.contains("Model: a model you added\n"), "{report}");
        assert_eq!(telling_words(&report), [""; 0], "{report}");
        assert_every_line_is_allowed(&report);
    }
    let chat = owner.ask("create_builder_chat", json!({"operation_id": "chat-1"}));
    let chat = &chat["result"]["session"]["session_id"];
    let revision = owner.ask("snapshot", json!({"campaign_id": CAMPAIGN}))["result"]["revision"].clone();

    // Errors as the player meets them, some of them naming a seed.
    let messages = [
        owner.refused(&format!("sing_to_{CHARACTER}"), json!({})),
        owner.refused(
            "rename_campaign",
            json!({"operation_id": "rename-1", "campaign_id": CAMPAIGN_NAME, "display_name": CAMPAIGN_NAME,
                   "expected_revision": revision}),
        ),
        owner.refused("install_package_file", json!({"source_path": FOLDER})),
        owner.refused("open_provider_setup", json!({"preset_id": SERVICE})),
        owner.refused("record_local_fault", json!({"category": PLAYER_SAID, "delta": 1})),
        // The model service refuses the message and quotes it back.
        owner.refused(
            "submit_session_input",
            json!({"session_id": chat, "attempt_id": "attempt-1", "message_id": "message-1",
                   "user_text": PLAYER_SAID}),
        ),
        // The player's own ruleset refuses, in its own words.
        owner.refused(
            "execute_action",
            json!({"campaign_id": CAMPAIGN, "action_id": "action-1", "idempotency_key": "key-1",
                   "writer": "dm", "expected_revision": revision, "turn_id": "scenario-turn-0",
                   "package_id": "example.heron", "tool_name": "hail_the_boat",
                   "parameters": {"sailor": "sailor-1"}, "session_id": SESSION}),
        ),
    ];
    let carried = messages.iter().filter(|message| !telling_words(message).is_empty()).count();
    assert!(carried >= 2, "the errors carry the seeds to the player: {messages:#?}");

    let open = json!({"campaign_id": CAMPAIGN, "session_id": SESSION, "message": messages[0],
                      "shown_at": "dom.js:12"});
    let report = owner.report(open);
    assert_eq!(telling_words(&report), [""; 0], "{report}");
    assert_every_line_is_allowed(&report);
    // It still says what went wrong, and with what.
    for said in [
        "Ruleset: a ruleset you added 1.4.0",
        "Service: a custom service (custom address)",
        "Model: plain-7b.Q4_K_M.gguf",
        "Message: Unsupported owner method: [...]",
        "Message: Your message was saved. The provider rejected the request. Check this connection's model",
        "(the report was opened from this one)",
        "Shown by: src-tauri/frontend/dom.js:12",
        "submit_session_input",
        "execute_action",
    ] {
        assert!(report.contains(said), "{said}\n{report}");
    }
    // An error the log never saw, from the page or the desktop window.
    let unknown = owner.report(json!({"message": PLAYER_SAID}));
    assert!(unknown.contains("1. (the report was opened from this one)\n   Message: left out"), "{unknown}");
    assert_eq!(telling_words(&unknown), [""; 0], "{unknown}");
    assert_every_line_is_allowed(&unknown);

    // The page can name a script of its own, and no other text gets in that way; nor can it open a
    // report that this owner didn't write.
    let page = owner.report(json!({"shown_at": "app.js:7"}));
    assert!(
        page.contains("1. (the report was opened from this one)\n   Shown by: src-tauri/frontend/app.js:7\n"),
        "{page}"
    );
    for place in [format!("{CHARACTER}.js:7"), format!("dom.js:{PLAYER_SAID}"), format!("{FOLDER}:7")] {
        let forged = owner.report(json!({"shown_at": place}));
        assert!(!forged.contains("opened from this one"), "{forged}");
        assert_eq!(telling_words(&forged), [""; 0], "{forged}");
        assert_every_line_is_allowed(&forged);
    }
    owner.refused("open_issue_page", json!({"report_id": PLAYER_SAID}));

    owner.close();
    let log = std::fs::read_to_string(folder.0.join("diagnostics/runtime.jsonl")).unwrap();
    assert_eq!(telling_words(&log), [""; 0], "{log}");
    assert!(log.contains("Unsupported owner method: [...]"), "{log}");

    // A log someone else wrote into brings nothing with it either.
    let forged = log
        .replace("Unsupported owner method: [...]", PLAYER_SAID)
        .replace("\"operation\": \"rename_campaign\"", &format!("\"operation\": \"{CHARACTER}\""));
    std::fs::write(folder.0.join("diagnostics/runtime.jsonl"), forged).unwrap();
    let mut owner = Owner::start(&database);
    let again = owner.report(json!({}));
    assert_eq!(telling_words(&again), [""; 0], "{again}");
    assert!(again.contains("submit_session_input"), "the last run's errors are kept: {again}");
    assert_every_line_is_allowed(&again);
    owner.close();
}

#[test]
fn a_shipped_model_is_named_and_a_quiet_app_says_so() {
    let folder = scratch("quiet");
    let mut owner = Owner::start(&folder.0.join("authority.sqlite3"));
    let report = owner.report(json!({}));
    assert!(report.contains("No errors in the last seven days."), "{report}");
    assert!(report.contains("Service: none chosen\nModel: none chosen\n"), "{report}");
    assert_every_line_is_allowed(&report);
    let saved = owner.ask(
        "save_provider_settings",
        json!({"provider_id": "openai", "preset_id": "openai", "credential": KEY, "model_id": "gpt-6-sol",
               "display_name": SERVICE, "model_name": CHARACTER, "context_window": 200_000,
               "transport": "responses", "make_default": true}),
    );
    assert_eq!(saved["ok"], true, "{saved}");
    let chosen =
        owner.ask("set_default_model", json!({"provider_id": "openai", "model_id": "openai/gpt-6-sol"}));
    assert_eq!(chosen["ok"], true, "{chosen}");
    let report = owner.report(json!({}));
    assert!(report.contains("Service: OpenAI API (hosted)\nModel: gpt-6-sol\n"), "{report}");
    assert_eq!(telling_words(&report), [""; 0], "{report}");
    assert_every_line_is_allowed(&report);
    owner.close();
}

/// The settings 0.4.2 wrote for a server on the player's own computer: nothing in them says which
/// names the server listed and which the player typed.
fn settings_from_0_4_2(address: &str) -> String {
    let mut settings = format!(
        "providers:
  attic:
    enabled: true
    preset_id: lm_studio
    mode: local
    name: {SERVICE}
    base_url: {address}
    api_key: ''
    headers: {{}}
    models:
"
    );
    for model in [MODEL, OWN_MODEL, TYPED_MODEL] {
        settings.push_str(&format!(
            "    - id: {model}
      name: {model}
      declared_context_window: null
      declared_context_source: unknown
      runtime_context_window: null
      runtime_context_source: unknown
      configured_context_window: 200000
      effective_context_window: 200000
      effective_context_source: user_configured
      declared_context_observed_at: null
      runtime_context_observed_at: null
      configured_context_observed_at: '2026-12-21T09:00:00+00:00'
      context_observed_at: '2026-12-21T09:00:00+00:00'
      configured_runtime_mismatch: false
      configured_declared_mismatch: false
      context_window: 200000
      context_window_source: user_configured
      max_output_tokens: 4096
      declared_max_output_tokens: null
      configured_output_tokens: null
      output_allowance_source: application_default
      documented_source: null
      documented_at: null
      builder_output_tokens: 4096
      transport: chat_completions
      supports_streaming: null
      supports_tools: null
"
        ));
    }
    settings
}

/// A player who comes from 0.4.2 need not save a model again: its server's list names it when it
/// next arrives, with their next message to the Game Master, or when they open the connection or
/// test the model in Settings.
#[test]
fn a_model_saved_in_0_4_2_is_named_once_its_server_lists_it() {
    let folder = scratch("from-0-4-2");
    let database = folder.0.join("authority.sqlite3");
    seed_campaign(&database);
    let address = refusing_model_server();
    let config = folder.0.join("config.yaml");
    let connection = json!({"provider_id": "attic", "preset_id": "lm_studio", "base_url": address,
                            "credential": "", "model_id": MODEL, "transport": "chat_completions"});
    let message = json!({"session_id": SESSION, "attempt_id": "attempt-1", "message_id": "message-1",
                         "turn_id": "scenario-turn-0", "user_text": PLAYER_SAID});
    let mut opened = connection.clone();
    opened.as_object_mut().unwrap().retain(|key, _| !matches!(key.as_str(), "model_id" | "transport"));
    for (method, params) in [
        ("submit_session_input", message),
        ("discover_provider_models", opened),
        ("validate_provider_model", connection),
    ] {
        std::fs::write(&config, settings_from_0_4_2(&address)).unwrap();
        let mut owner = Owner::start(&database);
        let open = json!({"campaign_id": CAMPAIGN, "session_id": SESSION});
        let before = owner.report(open.clone());
        assert!(before.contains("Service: LM Studio (local)\nModel: a model you added\n"), "{before}");
        owner.ask(method, params);
        let after = owner.report(open);
        assert!(
            after.contains("Service: LM Studio (local)\nModel: plain-7b.Q4_K_M.gguf\n"),
            "{method}: {after}"
        );
        assert_eq!(telling_words(&after), [""; 0], "{after}");
        assert_every_line_is_allowed(&after);
        owner.close();
        // It is kept, and only for names the server listed.
        let mut owner = Owner::start(&database);
        for (model, named) in [(MODEL, "plain-7b.Q4_K_M.gguf"), (TYPED_MODEL, "a model you added")] {
            let default = json!({"provider_id": "attic", "model_id": format!("attic/{model}")});
            assert_eq!(owner.ask("set_default_model", default)["ok"], true);
            let report = owner.report(json!({}));
            assert!(report.contains(&format!("Model: {named}\n")), "{method}: {report}");
        }
        owner.close();
        // The same list from a gateway elsewhere names nothing: its names can be an organisation's.
        let listed = std::fs::read_to_string(&config).unwrap();
        assert!(listed.contains("listed_models:") && listed.contains(&address), "{listed}");
        std::fs::write(&config, listed.replace(&address, "https://gateway.example/v1")).unwrap();
        let mut owner = Owner::start(&database);
        let far = owner.report(json!({"campaign_id": CAMPAIGN, "session_id": SESSION}));
        assert!(far.contains("Service: LM Studio (local)\nModel: a model you added\n"), "{method}: {far}");
        owner.close();
    }
}
