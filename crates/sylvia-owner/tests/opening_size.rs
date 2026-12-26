//! A campaign whose first request is larger than its model's context window: what Sylvia says
//! before anything is sent, what the request really takes, and how the player goes on once the
//! model has room. Played through the owner's own commands against a model server that refuses
//! every request over a size the test sets, in the words of the OpenAI API.

use serde_json::json;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::ready_campaigns::ready_campaign_catalog;
use sylvia_base::Json;
use sylvia_owner::dispatch::{dispatch, DispatchContext, Failure};
use sylvia_owner::method::Method;
use sylvia_owner::preinstall::preinstall_bundled;
use sylvia_provider::reply::provider_error_reply;
use sylvia_store::{AuthorityStore, StoreHandle};

const REPLY_ROOM: i64 = 4096;

/// What the server has loaded, for the model lists a local server answers with.
#[derive(Default)]
struct Loaded {
    /// The window the model is loaded with, in tokens; 0 when it isn't loaded.
    window: AtomicUsize,
    /// How many other models are installed on the server.
    others: AtomicUsize,
    /// It takes connections and never answers.
    silent: AtomicBool,
}

/// A Chat Completions server with a context window of `room` bytes.
struct ModelServer {
    url: String,
    room: Arc<AtomicUsize>,
    loaded: Arc<Loaded>,
    /// The chat requests' bodies.
    requests: Arc<Mutex<Vec<Json>>>,
    /// Every request of any kind: its first line, and the length of its body.
    asked: Arc<Mutex<Vec<(String, usize)>>>,
}

impl ModelServer {
    fn start(room: usize) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let (room, requests) = (Arc::new(AtomicUsize::new(room)), Arc::new(Mutex::new(Vec::new())));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (limit, seen, lines) = (Arc::clone(&room), Arc::clone(&requests), Arc::clone(&asked));
        let answers = Arc::new(Mutex::new(0));
        let loaded = Arc::new(Loaded::default());
        let has = Arc::clone(&loaded);
        // Ends with the test's process.
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (limit, seen, answers) = (Arc::clone(&limit), Arc::clone(&seen), Arc::clone(&answers));
                let (lines, has) = (Arc::clone(&lines), Arc::clone(&has));
                std::thread::spawn(move || answer(stream, &limit, &has, &seen, &lines, &answers));
            }
        });
        Self { url, room, loaded, requests, asked }
    }
}

/// The scene, and the Campaign File's "nothing changed" after it when the request offers it.
fn reply(request: &Json, answered: usize) -> (Json, &'static str) {
    let scene = "Rain drums on the road.";
    let file = request["tools"].as_array().and_then(|tools| {
        tools
            .iter()
            .filter_map(|tool| tool["function"]["name"].as_str())
            .find(|name| name.ends_with("update_campaign_file"))
    });
    match file {
        Some(name) if answered % 2 == 1 => {
            let arguments = json!({"state_change": "unchanged", "state_change_summary": "Nothing changes.",
                "revised_player_facing_response": [{"kind": "narration", "text": scene}]});
            let call = json!({"index": 0, "id": format!("call-{answered}"), "type": "function",
                "function": {"name": name, "arguments": arguments.to_string()}});
            (json!({"role": "assistant", "tool_calls": [call]}), "tool_calls")
        }
        _ => (json!({"role": "assistant", "content": scene}), "stop"),
    }
}

fn answer(
    mut stream: TcpStream,
    room: &AtomicUsize,
    loaded: &Loaded,
    seen: &Mutex<Vec<Json>>,
    asked: &Mutex<Vec<(String, usize)>>,
    answers: &Mutex<usize>,
) {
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
    let line = head.lines().next().unwrap().trim_end_matches(" http/1.1").to_owned();
    asked.lock().unwrap().push((line.clone(), body.len()));
    if loaded.silent.load(Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_secs(60));
        return;
    }
    let (status, kind, text) = if line == "get /api/v1/models" {
        // LM Studio's own list: the most a model can hold, and what each loaded copy holds.
        let window = loaded.window.load(Ordering::SeqCst);
        let copies = match window {
            0 => json!([]),
            _ => json!([{"id": "narrator", "config": {"context_length": window}}]),
        };
        let model = json!({"type": "llm", "key": "narrator", "display_name": "Narrator",
            "max_context_length": 131_072, "loaded_instances": copies,
            "capabilities": {"trained_for_tool_use": true}});
        ("200 OK", "application/json", json!({"models": [model]}).to_string())
    } else if line == "get /v1/models" {
        let others =
            (1..=loaded.others.load(Ordering::SeqCst)).map(|n| json!({"id": format!("narrator-{n}")}));
        let models: Vec<Json> = std::iter::once(json!({"id": "narrator"})).chain(others).collect();
        ("200 OK", "application/json", json!({"data": models}).to_string())
    } else if line != "post /v1/chat/completions" && line != "post /api/chat" {
        ("404 Not Found", "application/json", "{}".to_owned())
    } else {
        seen.lock().unwrap().push(serde_json::from_slice(&body).unwrap());
        if body.len() > room.load(Ordering::SeqCst) {
            let refusal = json!({"error": {
                "message": "This model's maximum context length was exceeded.",
                "type": "invalid_request_error", "param": "messages", "code": "context_length_exceeded",
            }});
            ("400 Bad Request", "application/json", refusal.to_string())
        } else {
            let request: Json = serde_json::from_slice(&body).unwrap();
            let mut answered = answers.lock().unwrap();
            let (delta, finish) = reply(&request, *answered);
            *answered += 1;
            let chunk = |delta: Json, finish: Json| {
                let row = json!({"id": "chat-1", "object": "chat.completion.chunk", "created": 0, "model": "m",
                    "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]});
                format!("data: {row}\n\n")
            };
            let text = chunk(delta, Json::Null) + &chunk(json!({}), json!(finish)) + "data: [DONE]\n\n";
            ("200 OK", "text/event-stream", text)
        }
    };
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        text.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(text.as_bytes());
}

/// Everything saved in `folder`: each table's rows, and each other file's bytes.
fn saved(folder: &Path) -> BTreeMap<String, Vec<String>> {
    let mut all = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(next) = folders.pop() {
        for entry in std::fs::read_dir(&next).unwrap().flatten() {
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
            if path.is_dir() {
                folders.push(path);
            } else if name.ends_with(".sqlite3") {
                tables(&path, &name, &mut all);
            } else if !name.contains(".sqlite3") {
                all.insert(path.display().to_string(), saved_file(&path));
            }
        }
    }
    all
}

fn saved_file(path: &Path) -> Vec<String> {
    vec![format!("{:?}", std::fs::read(path).unwrap())]
}

fn tables(database: &Path, name: &str, all: &mut BTreeMap<String, Vec<String>>) {
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY;
    let connection = rusqlite::Connection::open_with_flags(database, flags).unwrap();
    let mut listed = connection.prepare("SELECT name FROM sqlite_schema WHERE type = 'table'").unwrap();
    let names: Vec<String> =
        listed.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    for table in names {
        let mut read = connection.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let columns = read.column_count();
        let rows = read
            .query_map([], |row| {
                (0..columns)
                    .map(|column| row.get_ref(column).map(|value| format!("{value:?}")))
                    .collect::<Result<Vec<_>, _>>()
                    .map(|values| values.join("|"))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        all.insert(format!("{name}/{table}"), rows);
    }
}

struct Game {
    context: DispatchContext,
    folder: PathBuf,
    campaign: String,
    session: String,
    turn: String,
    /// The opening's attempt.
    opening: String,
}

impl Game {
    async fn call(&self, method: &str, params: Json) -> Result<Json, String> {
        call(&self.context, method, params).await
    }

    async fn size(&self) -> Json {
        self.call("opening_size", json!({"campaign_id": self.campaign, "session_id": self.session}))
            .await
            .unwrap()
    }

    async fn open(&self) -> Result<Json, String> {
        self.call(
            "start_dm_session",
            json!({"campaign_id": self.campaign, "session_id": self.session, "turn_id": self.turn}),
        )
        .await
    }

    async fn say(&self, name: &str, turn: &str, text: &str) -> Result<Json, String> {
        self.call(
            "submit_session_input",
            json!({"session_id": self.session, "turn_id": turn, "attempt_id": format!("attempt-{name}"),
                "message_id": format!("message-{name}"), "user_text": text, "ooc_text": null,
                "allow_public_web": false, "builder_start": false, "player_action_id": null,
                "automatic_response": false, "redirect_interruption_id": null, "campaign_ending_choice": null}),
        )
        .await
    }

    async fn retry(&self, failed: &str, name: &str) -> Result<Json, String> {
        let basis = self
            .call(
                "retryable_interruption",
                json!({"campaign_id": self.campaign, "failed_attempt_id": failed}),
            )
            .await
            .unwrap();
        self.call(
            "manual_retry_session",
            json!({"session_id": self.session, "interruption_id": basis["interruption_id"],
                "retry_id": name}),
        )
        .await
    }

    async fn index(&self) -> Json {
        self.call("campaign_index", json!({})).await.unwrap()
    }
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

async fn declare(context: &DispatchContext, url: &str, window: Option<i64>) {
    declare_as(context, "custom", url, window).await;
}

async fn declare_as(context: &DispatchContext, preset: &str, url: &str, window: Option<i64>) {
    let settings = json!({"provider_id": "served", "preset_id": preset, "display_name": "Served",
        "base_url": url, "credential": "none", "model_id": "narrator", "model_name": "Narrator",
        "context_window": window, "configured_context_window": window, "max_output_tokens": REPLY_ROOM,
        "transport": "chat_completions"});
    call(context, "save_provider_settings", settings).await.unwrap();
}

/// Runs `play` on a new ready-made campaign whose model `server` answers for.
async fn with_campaign<F: std::future::Future<Output = ()>>(
    name: &str,
    server: &ModelServer,
    window: Option<i64>,
    play: impl FnOnce(Arc<Game>) -> F,
) {
    let folder = play_campaign(name, server, window, play).await;
    let _ = std::fs::remove_dir_all(&folder);
}

/// [`with_campaign`], keeping the folder the campaign is saved in.
async fn play_campaign<F: std::future::Future<Output = ()>>(
    name: &str,
    server: &ModelServer,
    window: Option<i64>,
    play: impl FnOnce(Arc<Game>) -> F,
) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("opening-size-{name}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&root)));
    let installing = Arc::clone(&bundled);
    store.call(move |store| preinstall_bundled(store, &installing)).await.unwrap();
    store.narration().set_disconnect_grace(5.0).unwrap();
    let context =
        DispatchContext::new("owner-size".into(), folder.clone(), store.clone(), Arc::clone(&bundled));
    declare(&context, &server.url, window).await;
    let choices = call(&context, "model_choices", json!({})).await.unwrap();
    let model = choices.as_array().unwrap().iter().find(|row| row["provider_id"] == "served").unwrap();
    let ready = ready_campaign_catalog(&bundled).unwrap()[0].clone();
    let started = call(
        &context,
        "start_ready_campaign",
        json!({"operation_id": format!("{name}-start"), "template_id": ready["id"],
            "expected_content_sha256": ready["content_sha256"], "display_name": "Opening",
            "provider_id": "served", "model_id": model["model_id"]}),
    )
    .await
    .unwrap();
    let id = |key: &str| started[key].as_str().unwrap_or_else(|| panic!("no {key}: {started}")).to_owned();
    let game = Arc::new(Game {
        context,
        folder: folder.clone(),
        campaign: id("campaign_id"),
        session: id("dm_session_id"),
        turn: id("dm_turn_id"),
        opening: id("dm_attempt_id"),
    });
    play(Arc::clone(&game)).await;
    drop(game);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    folder
}

/// The size named before the start is the size of the request the start then sends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_size_named_before_the_start_is_the_size_that_is_sent() {
    let server = ModelServer::start(0);
    let (requests, asked) = (Arc::clone(&server.requests), Arc::clone(&server.asked));
    with_campaign("named", &server, Some(16_000), |game| async move {
        let before = saved(&game.folder);
        assert!(before.len() > 20, "every table is compared: {:?}", before.keys());
        let size = game.size().await;
        assert_eq!(size["window"], 16_000);
        assert_eq!(size["too_large"], true, "{size}");
        assert!(size["sentence"].as_str().unwrap().contains("holds 16,000 tokens"), "{size}");
        let started = std::time::Instant::now();
        assert_eq!(game.size().await, size, "asking again gives the same answer");
        println!("one measurement took {:?}", started.elapsed());
        let contacts = asked.lock().unwrap().clone();
        assert!(contacts.is_empty(), "nothing at all is asked of the server to measure it: {contacts:?}");
        assert_unchanged(&before, &saved(&game.folder));

        // Started anyway: the server refuses it, and the player reads the sizes plainly.
        let refusal = game.open().await.unwrap_err();
        assert!(refusal.contains("too small to start the campaign"), "{refusal}");
        assert!(refusal.contains("Your campaign is saved"), "{refusal}");
        let sent = requests.lock().unwrap().clone();
        let bytes = json!([sent[0]["messages"], sent[0]["tools"]]).to_string().len();
        let real = i64::try_from(bytes).unwrap() / 4;
        let needed = size["needed"].as_i64().unwrap() - REPLY_ROOM;
        assert!((needed - real).abs() * 50 < real, "named {needed} tokens, sent {real}");
    })
    .await;
}

fn assert_unchanged(before: &BTreeMap<String, Vec<String>>, after: &BTreeMap<String, Vec<String>>) {
    assert_eq!(before.keys().collect::<Vec<_>>(), after.keys().collect::<Vec<_>>());
    let changed: Vec<&String> = before.keys().filter(|key| before[*key] != after[*key]).collect();
    assert!(changed.is_empty(), "nothing is saved to measure it: {changed:?}");
}

/// A model on the player's own computer: its server is asked which models it has and how large a
/// window it loaded, and is given no text of the campaign.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_local_models_server_is_asked_only_what_it_has_loaded() {
    for preset in ["lm_studio", "ollama"] {
        let server = ModelServer::start(0);
        let (url, requests, asked) =
            (server.url.clone(), Arc::clone(&server.requests), Arc::clone(&server.asked));
        with_campaign(&format!("local-{preset}"), &server, Some(16_000), |game| async move {
            declare_as(&game.context, preset, &url, Some(16_000)).await;
            asked.lock().unwrap().clear();
            let settings = game.folder.join("config.yaml");
            // Its lines, whichever way this system ends them.
            let read = || std::fs::read_to_string(&settings).unwrap().replace('\r', "");
            let (mut before, chosen) = (saved(&game.folder), read());
            let size = game.size().await;
            assert_eq!(size["too_large"], true, "{size}");
            assert!(requests.lock().unwrap().is_empty(), "no message goes to the model");
            let asked = asked.lock().unwrap().clone();
            println!("{preset}: {asked:?}");
            assert!(!asked.is_empty(), "{preset} is asked for its loaded window");
            for (line, body) in asked {
                let about_models = line.starts_with("get ") || (line == "post /api/show" && body < 100);
                assert!(about_models, "{preset}: {line} with {body} bytes");
            }
            // The first list that arrives leaves the names it has in the settings, whoever asked for it.
            let noted = read();
            assert_eq!(noted, chosen + "    listed_models:\n    - narrator\n");
            before.insert(settings.display().to_string(), saved_file(&settings));
            assert_unchanged(&before, &saved(&game.folder));
            assert_eq!(game.size().await, size, "asking again gives the same answer");
            assert_unchanged(&before, &saved(&game.folder));
        })
        .await;
    }
}

/// Before each reply Ollama is asked about the chosen model, however many others are installed.
/// The list in Settings still says what every one of them can hold.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_asks_ollama_about_its_own_model_only() {
    let mut asked_for_one = Vec::new();
    for others in [0, 6] {
        let server = ModelServer::start(usize::MAX);
        let (url, loaded, asked) =
            (server.url.clone(), Arc::clone(&server.loaded), Arc::clone(&server.asked));
        loaded.others.store(others, Ordering::SeqCst);
        let mut before_the_reply = Vec::new();
        with_campaign(&format!("ollama-{others}"), &server, Some(200_000), |game| {
            let before_the_reply = &mut before_the_reply;
            async move {
                declare_as(&game.context, "ollama", &url, Some(200_000)).await;
                asked.lock().unwrap().clear();
                // Only what is asked before the model is sent the opening matters here.
                let _ = game.open().await;
                let lines = |asked: &Mutex<Vec<(String, usize)>>| {
                    asked.lock().unwrap().iter().map(|(line, _)| line.clone()).collect::<Vec<_>>()
                };
                let all = lines(&asked);
                let first = all.iter().position(|line| line.contains("chat")).expect("the opening is sent");
                before_the_reply.extend_from_slice(&all[..first]);
                println!("{others} other models: {before_the_reply:?}");

                asked.lock().unwrap().clear();
                let listed = json!({"preset_id": "ollama", "base_url": url, "provider_id": "", "credential": "",
                    "headers": {}, "query": ""});
                let listed = game.call("discover_provider_models", listed).await.unwrap();
                assert_eq!(listed["total"], others + 1, "{listed}");
                let about = lines(&asked).iter().filter(|line| *line == "post /api/show").count();
                assert_eq!(about, others + 1, "Settings asks about every model it lists");
            }
        })
        .await;
        asked_for_one.push(before_the_reply);
    }
    assert!(asked_for_one[0].iter().any(|line| line == "post /api/show"), "{asked_for_one:?}");
    assert_eq!(asked_for_one[0], asked_for_one[1], "other installed models cost a reply nothing");
}

/// The card's advice is true while Sylvia runs: a model loaded again with a larger window is
/// measured with it, and one loaded again with a smaller one too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_model_loaded_again_is_measured_with_its_new_window() {
    let server = ModelServer::start(usize::MAX);
    let (url, loaded) = (server.url.clone(), Arc::clone(&server.loaded));
    with_campaign("loaded-again", &server, Some(200_000), |game| async move {
        loaded.window.store(8_192, Ordering::SeqCst);
        declare_as(&game.context, "lm_studio", &url, None).await;
        for (window, too_large) in [(8_192, true), (65_536, false), (8_192, true), (131_072, false)] {
            loaded.window.store(window, Ordering::SeqCst);
            let size = game.size().await;
            assert_eq!(size["window"], window, "{size}");
            assert_eq!(size["too_large"], too_large, "{size}");
        }
    })
    .await;
}

/// A size nobody can read now is never given as one that fits: the server is off, answers too
/// late, or lists the model without having loaded it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_window_that_cannot_be_read_now_is_not_named() {
    let server = ModelServer::start(usize::MAX);
    let (url, loaded) = (server.url.clone(), Arc::clone(&server.loaded));
    with_campaign("unread", &server, Some(200_000), |game| async move {
        loaded.window.store(200_000, Ordering::SeqCst);
        declare_as(&game.context, "lm_studio", &url, None).await;
        assert_eq!(game.size().await["too_large"], false);

        loaded.window.store(0, Ordering::SeqCst);
        assert_eq!(game.size().await, json!({"unread": true}), "listed, not loaded");

        loaded.silent.store(true, Ordering::SeqCst);
        let asked = json!({"campaign_id": game.campaign, "session_id": game.session});
        let started = std::time::Instant::now();
        game.call("opening_size", asked).await.unwrap_err();
        assert!(started.elapsed().as_secs() < 10, "it waited {:?}", started.elapsed());

        // Nothing listens there any more.
        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        declare_as(&game.context, "lm_studio", &format!("http://{closed}/v1"), None).await;
        assert_eq!(game.size().await, json!({"unread": true}), "the server is off");
    })
    .await;
}

/// A campaign whose opening waits can go to the Trash and come back: it is measured again, and
/// its opening starts on the turn it left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_waiting_opening_starts_after_the_trash_and_back() {
    let server = ModelServer::start(usize::MAX);
    with_campaign("trash", &server, Some(16_000), |game| async move {
        assert_eq!(game.size().await["too_large"], true);
        let revision = game.index().await[0]["revision"].clone();
        game.call(
            "trash_campaign",
            json!({"operation_id": "to-trash", "campaign_id": game.campaign, "expected_revision": revision,
                "designated_session_id": game.session}),
        )
        .await
        .unwrap();
        let revision = game.index().await[0]["revision"].clone();
        game.call(
            "restore_trashed_campaign",
            json!({"operation_id": "from-trash", "campaign_id": game.campaign, "expected_revision": revision}),
        )
        .await
        .unwrap();
        assert_eq!(game.size().await["too_large"], true);
        assert_eq!(game.index().await[0]["turn_id"], game.turn.as_str(), "the same turn is open");
        game.open().await.unwrap();
    })
    .await;
}

/// While a model's server keeps Sylvia waiting for its window, everything else is answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_waits_behind_a_server_that_does_not_answer() {
    let server = ModelServer::start(usize::MAX);
    let url = server.url.clone();
    let chat = Arc::new(Mutex::new(Json::Null));
    let saved_chat = Arc::clone(&chat);
    let folder = play_campaign("waiting", &server, Some(200_000), |game| async move {
        declare_as(&game.context, "lm_studio", &url, None).await;
        *saved_chat.lock().unwrap() = json!({"campaign_id": game.campaign, "session_id": game.session});
    })
    .await;
    server.loaded.silent.store(true, Ordering::SeqCst);

    let mut owner = Command::new(env!("CARGO_BIN_EXE_sylvia-gm-owner"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the owner starts");
    let mut stdin = owner.stdin.take().unwrap();
    let mut lines = BufReader::new(owner.stdout.take().unwrap()).lines();
    let mut read = || serde_json::from_str::<Json>(&lines.next().unwrap().unwrap()).unwrap();
    let launch = json!({"type": "launch", "secret_hex": "00".repeat(32),
        "database_path": folder.join("authority.sqlite3"), "owner_id": "opening-size-test"});
    writeln!(stdin, "{launch}").unwrap();
    assert_eq!(read()["type"], "ready");
    let size = json!({"id": "size", "method": "opening_size", "params": *chat.lock().unwrap()});
    let index = json!({"id": "index", "method": "campaign_index", "params": {}});
    writeln!(stdin, "{size}\n{index}").unwrap();
    let first = read();
    assert_eq!(first["id"], "index", "the list of campaigns doesn't wait: {first}");
    assert_eq!(first["ok"], true, "{first}");
    let second = read();
    assert_eq!(second["id"], "size");
    assert_eq!(second["ok"], false, "{second}");
    drop(stdin);
    owner.wait().unwrap();
    let _ = std::fs::remove_dir_all(&folder);
}

/// A local server that answers and lists the model without saying how large a window it has leaves
/// the size unread, each time it is asked. A size the player sets for it stands.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_local_server_that_gives_no_size_leaves_the_window_unread() {
    let server = ModelServer::start(usize::MAX);
    let (url, requests, asked) =
        (server.url.clone(), Arc::clone(&server.requests), Arc::clone(&server.asked));
    with_campaign("no-size", &server, Some(200_000), |game| async move {
        for preset in ["ollama", "llama_cpp", "vllm", "localai"] {
            declare_as(&game.context, preset, &url, None).await;
            for time in ["first", "again"] {
                asked.lock().unwrap().clear();
                assert_eq!(game.size().await, json!({"unread": true}), "{preset}, {time}");
                let asked = asked.lock().unwrap().clone();
                assert!(
                    asked.iter().any(|(line, _)| line == "get /v1/models"),
                    "{preset}, {time}: {asked:?}"
                );
            }
            assert!(requests.lock().unwrap().is_empty(), "{preset}: nothing is sent to the model");

            declare_as(&game.context, preset, &url, Some(200_000)).await;
            assert_eq!(game.size().await["too_large"], false, "{preset}: the player's own size");
        }
    })
    .await;
}

/// Without a declared window, or with one that is large enough, the start is as it always was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_window_that_is_large_enough_or_not_declared_is_not_too_small() {
    let server = ModelServer::start(usize::MAX);
    let url = server.url.clone();
    with_campaign("enough", &server, Some(200_000), |game| async move {
        assert_eq!(game.size().await["too_large"], false);
        declare(&game.context, &url, None).await;
        assert_eq!(game.size().await, json!({"unread": true, "asks": false}), "at home, and nothing to ask");
        game.open().await.unwrap();
    })
    .await;
}

/// A model on this computer or its network saved as a custom connection, with no limit set, leaves
/// the size unread. One at a public address has nothing to compare, and nothing is sent to either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_custom_connection_at_home_leaves_the_window_unread_and_a_public_one_does_not() {
    let server = ModelServer::start(usize::MAX);
    let (url, requests, asked) =
        (server.url.clone(), Arc::clone(&server.requests), Arc::clone(&server.asked));
    with_campaign("home-address", &server, Some(200_000), |game| async move {
        let at_home = json!({"unread": true, "asks": false});
        for address in [url.as_str(), "http://192.168.1.20:1234/v1", "http://games-room.lan:1234/v1"] {
            declare(&game.context, address, None).await;
            asked.lock().unwrap().clear();
            assert_eq!(game.size().await, at_home, "{address}");
            assert!(asked.lock().unwrap().is_empty(), "{address}: the server is asked nothing");
            declare(&game.context, address, Some(16_000)).await;
            assert_eq!(game.size().await["too_large"], true, "{address}: measured against the limit set");
        }
        for address in ["https://models.example.com/v1", "http://203.0.113.7:1234/v1"] {
            declare(&game.context, address, None).await;
            assert_eq!(game.size().await, Json::Null, "{address}");
        }
        assert!(requests.lock().unwrap().is_empty(), "nothing is sent to the model");
    })
    .await;
}

/// On a model whose limit nobody has set, a refused opening says why, that the campaign is saved
/// and where to set the limit, and Retry then starts that same campaign.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_opening_on_a_model_with_no_limit_says_where_to_set_one() {
    for preset in ["custom", "llama_cpp"] {
        let server = ModelServer::start(0);
        let (url, room) = (server.url.clone(), Arc::clone(&server.room));
        with_campaign(&format!("no-limit-{preset}"), &server, Some(200_000), |game| async move {
            declare_as(&game.context, preset, &url, None).await;
            let refusal = game.open().await.unwrap_err();
            for words in [
                "This model's context window is too small to start the campaign.",
                "Your campaign is saved.",
                "then press Retry.",
                "Set this model's limit in Settings, Models: Model settings, Advanced model settings",
            ] {
                assert!(refusal.contains(words), "{preset}: {refusal}");
            }
            assert_eq!(game.index().await[0]["campaign_id"], game.campaign.as_str(), "it is still there");
            room.store(usize::MAX, Ordering::SeqCst);
            let started = game.retry(&game.opening, "retry-opening").await.unwrap();
            assert!(!started["canonical"].as_array().unwrap().is_empty(), "{preset}: {started}");
        })
        .await;
    }
}

/// The words of a refusal are true: Retry goes on once the model has room, for the opening and
/// for a reply, and a new message is not taken before that.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn retry_goes_on_once_the_model_has_room() {
    let server = ModelServer::start(0);
    let room = Arc::clone(&server.room);
    with_campaign("room", &server, Some(16_000), |game| async move {
        let refusal = game.open().await.unwrap_err();
        assert!(refusal.contains("then press Retry"), "{refusal}");
        room.store(usize::MAX, Ordering::SeqCst);
        game.retry(&game.opening, "retry-opening").await.unwrap();

        room.store(0, Ordering::SeqCst);
        let turn = game.index().await[0]["turn_id"].as_str().unwrap().to_owned();
        let refusal = game.say("one", &turn, "I look down the road.").await.unwrap_err();
        assert!(refusal.contains("Your message was saved. This reply has outgrown"), "{refusal}");
        assert!(refusal.contains("then press Retry"), "{refusal}");
        room.store(usize::MAX, Ordering::SeqCst);
        let held = game.say("two", &turn, "I walk on.").await.unwrap_err();
        assert!(held.contains("Retry or resolve the interrupted turn first"), "{held}");
        let answered = game.retry("attempt-one", "retry-reply").await.unwrap();
        assert!(!answered["canonical"].as_array().unwrap().is_empty(), "{answered}");
    })
    .await;
}
