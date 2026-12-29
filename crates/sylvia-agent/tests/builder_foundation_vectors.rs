//! Compare the Builder foundations (B1) with the frozen Python: the mode, the tracked skills,
//! the first-reply title, the question form, the provider history projection and native
//! continuation, the Builder prompt and the tool evidence.
//!
//! Regenerate with `tests/vectors/generate_builder_foundation_vectors.py` (needs the snapshot's
//! Python).

mod intended;

use serde_json::json;
use sylvia_agent::builder::evidence::{
    builder_durable_tool_result, builder_tool_evidence, tool_call_details,
};
use sylvia_agent::builder::history::{
    builder_native_request, coalesce_builder_responses, provider_history, NativeReader,
};
use sylvia_agent::builder::mode::AgentMode;
use sylvia_agent::builder::prompt::{builder_prompt, creation_subflow_purpose, effective_tracked_skill};
use sylvia_agent::builder::question_answers::{builder_question_answer_content, builder_question_details};
use sylvia_agent::builder::skills::{builder_skill_references, load_builder_skill};
use sylvia_agent::builder::title::{opening_title, FirstReplyTitle};
use sylvia_base::hash::sha256_hex;
use sylvia_base::{json, CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::authority::WriterRole;
use sylvia_domain::session::{
    SessionContext, SessionMessage, SessionMessageKind, SessionRecord, SessionRecordFields,
};

const VECTORS_PATH: &str = "tests/vectors/builder_foundation_vectors.json";

fn vectors() -> Json {
    json::loads(include_str!("vectors/builder_foundation_vectors.json")).expect("vector file is valid JSON")
}

/// `SYLVIA_RERECORD_VECTORS=1`: the tracked skills follow the shipped content (the Builder's worked
/// examples are byte copies of shipped Plans), so their expected loads, and the hashes of the
/// prompts that embed them, are re-recorded from Rust when that content changes on purpose
/// (docs/rust-port/comparison-tool.md, "Re-recording a behaviour vector"). Everything else in this
/// file stays Python's.
fn rerecording() -> bool {
    std::env::var_os("SYLVIA_RERECORD_VECTORS").is_some_and(|value| value == "1")
}

/// Write `vectors` back in the file's own form (compact, ASCII, one final newline), after checking
/// that form reproduces the committed file, so nothing but the re-recorded values can change.
fn rerecord(original: &Json, vectors: &Json) {
    let form = |value: &Json| {
        format!(
            "{}
",
            sylvia_base::json::dumps(value, sylvia_base::json::Dump::WIRE)
        )
    };
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(VECTORS_PATH);
    let committed = std::fs::read_to_string(&path).unwrap();
    assert_eq!(form(original), committed, "{VECTORS_PATH} is not in the form re-recording writes");
    std::fs::write(&path, form(vectors)).unwrap();
}

fn text(value: &Json) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn context(spec: &Json) -> SessionContext {
    let session = &spec["session"];
    let role = match session["role"].as_str().unwrap() {
        "builder" => WriterRole::Builder,
        "dm" => WriterRole::Dm,
        other => panic!("role {other}"),
    };
    let session = SessionRecord::new(SessionRecordFields {
        session_id: text(&session["session_id"]).unwrap(),
        campaign_id: text(&session["campaign_id"]),
        role,
        provider_id: text(&session["provider_id"]).unwrap(),
        model_id: text(&session["model_id"]).unwrap(),
        selected_skill: text(&session["selected_skill"]),
        ..Default::default()
    })
    .unwrap();
    let messages = spec["messages"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(index, row)| {
            SessionMessage::new(
                session.session_id(),
                index as i64 + 1,
                row[1].as_str().unwrap(),
                SessionMessageKind::parse(row[0].as_str().unwrap()).unwrap(),
                &row[2],
                None,
            )
            .unwrap()
        })
        .collect();
    SessionContext { session, messages }
}

/// Python's `[class, message, code]`; a built-in exception has no code, so Rust's is not compared.
fn outcome<T>(result: CodedResult<T>, python: &Json, ok: impl FnOnce(T) -> Json) -> Json {
    match result {
        Ok(value) => json!(["ok", ok(value)]),
        Err(CodedError { code, message, error_type, .. }) => {
            let code = if python.get(2).is_some_and(Json::is_null) { Json::Null } else { json!(code) };
            json!([error_type.unwrap_or("CommandRejected"), message, code])
        }
    }
}

fn maps(value: &Json) -> Vec<JsonMap> {
    value.as_array().unwrap().iter().map(|item| item.as_object().unwrap().clone()).collect()
}

fn list(items: Vec<JsonMap>) -> Json {
    Json::Array(items.into_iter().map(Json::Object).collect())
}

/// The loader's room rule and departure D43: the Ruleset skill's scenario paragraph gained one
/// sentence (178 characters): scenarios run without the tool loader, each request listing the tools
/// offered so far and which can be called. It also has a section (4,645 characters) on
/// what a revision must keep for saved campaigns to update and what it tells the player, a paragraph
/// (325 characters) on a control's lists, one sentence (196 characters) on what a creature does by itself, 347
/// characters on what an update does with saved characters, and 374 on the values the rules know better
/// than a new character's maker. 0.4.1
/// recorded only the hashes and lengths of that skill and of the Ruleset Builder prompt that includes
/// it, so their new values are named here, replacing only Python's old ones.
fn row_74(python: &Json) -> Json {
    const SKILL: (&str, &str) = (
        "4efb46ab4919d3942b63c91ab8d5a940b5eb38afc4ead2e01e091e187665c5c2",
        "4350068741a70ea8a054803d96cf3097e98d023fe806efc604539fdb870610cb",
    );
    const PROMPT: (&str, &str) = (
        "8a1ebb75c80d936009abde42e32711ba367be71f652be60851e11116f3209b72",
        "8d1fa3424ba4b28c12c3ca90c0513e0b8d8d1ce35b226adcdd0fdf573c2e3192",
    );
    let mut value = python.clone();
    if value == json!(["ok", SKILL.0]) {
        value = json!(["ok", SKILL.1]);
    }
    if value["sha256"] == PROMPT.0 && value["length"] == 19_018 {
        value["sha256"] = json!(PROMPT.1);
        value["length"] = json!(25_084);
    }
    value
}

struct Failures(Vec<String>, usize);

impl Failures {
    fn check(&mut self, what: impl std::fmt::Display, python: &Json, rust: Json) {
        self.1 += 1;
        let python = &row_74(python);
        let python = &intended::expected("builder_foundations", &what.to_string(), &rust, python);
        if &rust != python {
            let (python, rust) = (python.to_string(), rust.to_string());
            self.0.push(format!(
                "{what}: python {}, rust {}",
                &python[..python.len().min(500)],
                &rust[..rust.len().min(500)]
            ));
        }
    }
}

#[test]
fn builder_foundations_match_python() {
    let vectors = vectors();
    let mut failures = Failures(Vec::new(), 0);

    let modes: Vec<Json> = [AgentMode::BuilderInterview, AgentMode::BuilderFreeform, AgentMode::DmSession]
        .map(|mode| json!(mode.as_str()))
        .to_vec();
    failures.check("modes", &vectors["modes"], Json::Array(modes));
    for value in vectors["modes"].as_array().unwrap() {
        assert_eq!(AgentMode::parse(value.as_str().unwrap()).map(AgentMode::as_str), value.as_str());
    }

    let mut recorded = vectors.clone();
    for (index, case) in vectors["skills"].as_array().unwrap().iter().enumerate() {
        let name = case["name"].as_str().unwrap();
        let references = outcome(builder_skill_references(name), &case["references"], |list| json!(list));
        recorded["skills"][index]["references"] = references.clone();
        failures.check(format!("skill {name} references"), &case["references"], references);
        for (reference, python) in case["loads"].as_object().unwrap() {
            let chosen = (!reference.is_empty()).then_some(reference.as_str());
            let rust = outcome(load_builder_skill(name, chosen), python, |skill| {
                json!(sha256_hex(skill.text.as_bytes()))
            });
            // Re-recording never rewrites a recorded value that `row_74` already maps to this one.
            if row_74(python) != rust {
                recorded["skills"][index]["loads"][reference.as_str()] = rust.clone();
            }
            failures.check(format!("skill {name} load {reference}"), python, rust);
        }
    }
    // A prompt with a tracked skill embeds that skill's shipped text, so its hash follows the
    // skill too (#722 added a Campaign Plan reference and paragraph).
    for (index, case) in vectors["prompts"].as_array().unwrap().iter().enumerate() {
        if case["skill"].is_null() {
            continue;
        }
        let prompt = builder_prompt(&context(&case["context"])).unwrap();
        let (sha256, length) = (json!(sha256_hex(prompt.as_bytes())), json!(prompt.chars().count()));
        let mapped = row_74(case);
        if mapped["sha256"] == sha256 && mapped["length"] == length {
            continue;
        }
        recorded["prompts"][index]["sha256"] = sha256;
        recorded["prompts"][index]["length"] = length;
    }
    if rerecording() {
        rerecord(&vectors, &recorded);
        return;
    }

    for pair in vectors["titles"]["openings"].as_array().unwrap() {
        failures.check(
            format!("opening {}", pair[0]),
            &pair[1],
            json!(opening_title(pair[0].as_str().unwrap())),
        );
    }
    for case in vectors["titles"]["feeds"].as_array().unwrap() {
        let mut stripper = FirstReplyTitle::new();
        let outputs: Vec<Json> = case["chunks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|chunk| json!(stripper.feed(chunk[0].as_str().unwrap(), chunk[1].as_bool().unwrap())))
            .collect();
        failures.check(
            format!("feed {}", case["chunks"]),
            &json!([case["outputs"], case["title"]]),
            json!([outputs, stripper.title]),
        );
    }

    for pair in vectors["questions"]["details"].as_array().unwrap() {
        let rust = builder_question_details(pair[0].as_object().unwrap()).map_or(Json::Null, Json::Object);
        failures.check(format!("details {}", pair[0]), &pair[1], json!(["ok", rust]));
    }
    for case in vectors["questions"]["answers"].as_array().unwrap() {
        let result = builder_question_answer_content(
            &context(&case["context"]),
            &case["answers"],
            case["text"].as_str().unwrap(),
        );
        let rust = outcome(result, &case["outcome"], Json::Object);
        failures.check(format!("answers {}", case["name"]), &case["outcome"], rust);
    }

    for case in vectors["histories"].as_array().unwrap() {
        let exclude = case["exclude"].as_str();
        let rust = outcome(provider_history(&context(&case["context"]), exclude), &case["outcome"], list);
        failures.check(format!("history {} without {:?}", case["name"], exclude), &case["outcome"], rust);
    }
    for pair in vectors["coalesce"].as_array().unwrap() {
        failures.check(
            format!("coalesce {}", pair[0]),
            &pair[1],
            list(coalesce_builder_responses(maps(&pair[0]))),
        );
    }

    let native = &vectors["native"];
    let messages = maps(&native["messages"]);
    for case in native["cases"].as_array().unwrap() {
        let retained = native["natives"][case["native"].as_str().unwrap()].as_object().unwrap().clone();
        let read = move |id: &str| retained.get(id).and_then(Json::as_object).cloned();
        let identity =
            case["identity"].as_array().map(|pair| (pair[0].as_str().unwrap(), pair[1].as_str().unwrap()));
        let reader: Option<NativeReader<'_>> =
            if case["read"].as_bool().unwrap() { Some(&read) } else { None };
        let result = builder_native_request(
            &messages,
            case["transport"].as_str(),
            reader,
            case["resend"].as_bool().unwrap(),
            identity,
        );
        let rust = outcome(result, &case["outcome"], list);
        let what = format!(
            "native {} {} resend={} {} read={}",
            case["transport"], case["native"], case["resend"], case["identity"], case["read"]
        );
        failures.check(what, &case["outcome"], rust);
    }

    for case in vectors["prompts"].as_array().unwrap() {
        let context = context(&case["context"]);
        let prompt = builder_prompt(&context).unwrap();
        let rust = json!({
            "purpose": creation_subflow_purpose(&context), "skill": effective_tracked_skill(&context),
            "sha256": sha256_hex(prompt.as_bytes()), "length": prompt.chars().count(),
        });
        let python = json!({"purpose": case["purpose"], "skill": case["skill"], "sha256": case["sha256"], "length": case["length"]});
        failures.check(format!("prompt {}", case["name"]), &python, rust);
    }

    let evidence = &vectors["evidence"];
    let details = tool_call_details(&maps(&evidence["messages"]));
    let keys: Vec<&String> = details.keys().collect();
    let python_keys: Vec<&String> = evidence["details"].as_object().unwrap().keys().collect();
    failures.check("detail order", &json!(python_keys), json!(keys));
    let details_json =
        Json::Object(details.iter().map(|(id, call)| (id.clone(), Json::Object(call.clone()))).collect());
    failures.check("details", &evidence["details"], details_json);
    for pair in evidence["tools"].as_array().unwrap() {
        let rust =
            outcome(builder_tool_evidence(pair[0].as_object().unwrap(), &details), &pair[1], Json::Object);
        failures.check(format!("evidence {}", pair[0]), &pair[1], rust);
    }
    for case in evidence["durable"].as_array().unwrap() {
        let rust = builder_durable_tool_result(case[0].as_str().unwrap(), &case[1]);
        failures.check(format!("durable {}", case[1]), &case[2], rust);
    }

    let Failures(failures, total) = failures;
    assert!(failures.is_empty(), "{} of {total} checks differ:\n{}", failures.len(), failures.join("\n"));
    intended::assert_all_met("builder_foundations");
}
