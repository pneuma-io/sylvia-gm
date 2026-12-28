//! What both package mechanic replays share: building a case's declaration, context and runtime,
//! and running it into the generator's record shape. They were recorded on 0.4.1's shipped
//! runtimes, which are read from the frozen copy (`shipped::recorded`).

#[path = "../shipped/mod.rs"]
pub mod shipped;

use serde_json::{json, Value as Json};
use sylvia_app::package_mechanic::{materialize_package_mechanic, MechanicFailure};
use sylvia_app::package_runtime::PackageRuntimeFailure;
use sylvia_domain::authority::{
    MechanicContext, MechanicOutcome, MechanicsChoiceAnswer, MechanicsChoiceOption, MechanicsChoiceRequest,
    MechanicsChoiceResolution,
};
use sylvia_domain::package_library::ToolDeclaration;
use sylvia_engine::exec::handlers::with_identity_shuffle_for_vectors;

pub fn hex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

pub fn strings(value: &Json) -> Vec<String> {
    value.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_owned()).collect()
}

pub fn declaration(value: &Json) -> ToolDeclaration {
    ToolDeclaration {
        name: value["name"].as_str().unwrap().into(),
        capability: value["capability"].as_str().unwrap().into(),
        input_schema: value["input_schema"].as_object().unwrap().clone(),
        state_predicates: Vec::new(),
        turn_statuses: strings(&value["turn_statuses"]),
        writers: strings(&value["writers"]),
    }
}

pub fn request(value: &Json) -> MechanicsChoiceRequest {
    MechanicsChoiceRequest {
        choice_id: value["choice_id"].as_str().unwrap().into(),
        prompt: value["prompt"].as_str().unwrap().into(),
        options: value["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| MechanicsChoiceOption {
                option_id: pair[0].as_str().unwrap().into(),
                label: pair[1].as_str().unwrap().into(),
            })
            .collect(),
        decline: None,
    }
}

pub fn request_json(request: &MechanicsChoiceRequest) -> Json {
    json!({"choice_id": request.choice_id, "prompt": request.prompt,
           "options": request.options.iter().map(|o| json!([o.option_id, o.label])).collect::<Vec<_>>()})
}

/// A context's state, kept once in the vector file's `states` table when it is a reference.
pub fn state<'v>(value: &'v Json, states: &'v Json) -> &'v Json {
    match value.get("$state").and_then(Json::as_str) {
        Some(digest) => &states[digest],
        None => value,
    }
}

pub fn context(value: &Json, states: &Json) -> MechanicContext {
    let resolution = &value["choice_resolution"];
    MechanicContext {
        campaign_id: value["campaign_id"].as_str().unwrap().into(),
        campaign_revision: 1,
        turn_id: value["turn_id"].as_str().unwrap().into(),
        action_id: value["action_id"].as_str().unwrap().into(),
        state: state(&value["state"], states).as_object().unwrap().clone(),
        parameters: value["parameters"].as_object().unwrap().clone(),
        participants: value["participants"].as_object().unwrap().clone(),
        by_player: false,
        choice_resolution: (!resolution.is_null()).then(|| MechanicsChoiceResolution {
            choice_id: resolution["choice_id"].as_str().unwrap().into(),
            option_id: resolution["option_id"].as_str().unwrap().into(),
            expected_request: request(&resolution["expected_request"]),
            prior_answers: resolution["prior_answers"]
                .as_array()
                .unwrap()
                .iter()
                .map(|answer| MechanicsChoiceAnswer {
                    resolution_id: answer["resolution_id"].as_str().unwrap().into(),
                    request: request(&answer["request"]),
                    option_id: answer["option_id"].as_str().unwrap().into(),
                    session_id: answer["session_id"].as_str().map(str::to_owned),
                    set_aside: false,
                })
                .collect(),
        }),
    }
}

pub fn outcome_json(outcome: &MechanicOutcome) -> Json {
    json!({
        "result": outcome.result,
        "mutations": outcome.mutations.iter().map(|m| json!([m.namespace, m.key, m.value])).collect::<Vec<_>>(),
        "participant_mutations": outcome.participant_mutations.iter().map(|m| json!([m.participant_id, m.data])).collect::<Vec<_>>(),
        "consequences": outcome.consequences,
        "choice": outcome.choice.as_ref().map(request_json),
    })
}

pub struct Runtimes<'v> {
    pub documents: &'v serde_json::Map<String, Json>,
    pub states: &'v Json,
    pub riichi: Vec<u8>,
}

impl Runtimes<'_> {
    pub fn bytes(&self, reference: &Json) -> Vec<u8> {
        if let Some(digest) = reference.get("document").and_then(Json::as_str) {
            let document = &self.documents[digest];
            if let Some(text) = document.as_str() {
                return hex(text);
            }
            // A large runtime a test edited, kept as a line patch of SRD Lite's runtime: each
            // `[start, end, hex]` replaces base bytes `start..end`, in order.
            assert_eq!(document["base"], "srd-lite");
            let base =
                std::fs::read(shipped::recorded("rulesets/srd-lite/runtime/ruleset.yaml")).expect("SRD Lite");
            let mut out = Vec::with_capacity(base.len());
            let mut at = 0;
            for edit in document["patch"].as_array().unwrap() {
                let (start, end) = (edit[0].as_u64().unwrap() as usize, edit[1].as_u64().unwrap() as usize);
                out.extend_from_slice(&base[at..start]);
                out.extend(hex(edit[2].as_str().unwrap()));
                at = end;
            }
            out.extend_from_slice(&base[at..]);
            return out;
        }
        if reference.get("riichi").is_some() {
            return self.riichi.clone();
        }
        std::fs::read(shipped::recorded(reference["source"].as_str().unwrap())).expect("a shipped runtime")
    }
}

/// One case's record, in the generator's shape.
pub fn record(case: &Json, runtimes: &Runtimes<'_>) -> Json {
    let data = runtimes.bytes(&case["runtime"]);
    let mechanic = match materialize_package_mechanic(
        case["package_id"].as_str().unwrap(),
        case["package_version"].as_str().unwrap(),
        case["package_sha256"].as_str().unwrap(),
        &declaration(&case["declaration"]),
        &data,
        &[],
    ) {
        Ok(mechanic) => mechanic,
        Err(PackageRuntimeFailure::Rejected(error)) => {
            return json!({"materialize": ["PackageRuntimeError", error.message]})
        }
        Err(PackageRuntimeFailure::Uncaught { class, message }) => {
            return json!({"materialize": [class, message]})
        }
    };
    match with_identity_shuffle_for_vectors(|| mechanic.execute(&context(&case["context"], runtimes.states)))
    {
        Ok(outcome) => {
            let record = outcome_json(&outcome);
            let encoded = sylvia_base::json::canonical_bytes(&record);
            if encoded.len() > 4096 {
                let digest: String =
                    sylvia_base::hash::sha256(&encoded).iter().map(|b| format!("{b:02x}")).collect();
                json!({"outcome_sha256": digest, "status": outcome.result.get("status")})
            } else {
                json!({"outcome": record})
            }
        }
        Err(MechanicFailure::Rejected(error)) => {
            let details = error.mechanics().expect("a precondition refusal carries its reasons");
            json!({"rejected": [error.message(), details.refusal_reasons, details.field_paths]})
        }
        Err(MechanicFailure::NotWorkedOut(failed)) => json!({"not_worked_out": format!("{failed:?}")}),
        Err(MechanicFailure::Failed { class, message, cause }) => json!({"failed": [class, message, cause]}),
    }
}
