//! The Builder's Ruleset draft tools.
//!
//! `check_ruleset_draft` materializes the workspace's `ruleset-draft/` and runs the ordinary
//! package and runtime admission on it. `test_ruleset_draft` runs the materialized archive's
//! saved scenarios in the worker process (`sylvia_app::ruleset_testing`). Neither changes the
//! draft, the library or a campaign. A refusal from either (an `AuthorityError`) is the
//! tool's rejection with the validator's correction details; any other exception is the tool's
//! own error.
//!
//! `publish_ruleset_candidate` publishes the draft through the owner
//! once its saved tests pass against the same closure.

use super::is_authority_error;
use super::tools::{ToolHandler, ToolSpec, ToolsetName};
use crate::tool_args::NoArguments;
use crate::tool_reply::Reply;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_app::package_library::{validate_admitted_package_authoring, validate_admitted_package_runtimes};
use sylvia_app::package_materializer::{
    export_ruleset_candidate, materialize_ruleset_draft, ruleset_install_id,
};
use sylvia_app::ruleset_check::draft_warnings;
use sylvia_app::ruleset_testing::{run_ruleset_tests_with, WorkerCommand};
use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_domain::package_archive::admit_package_archive;
use sylvia_domain::DomainError;

/// `cancelled()`: whether the turn's provider work was stopped.
pub type Cancelled = Arc<dyn Fn() -> bool + Send + Sync>;

/// `run_ruleset_tests`'s default timeout, which the test tool keeps.
const TEST_TIMEOUT_SECONDS: f64 = 120.0;

/// `ruleset_validation_failure(error)`: the validator's public correction details, for checking
/// and publication alike.
pub fn ruleset_validation_failure(error: &DomainError) -> JsonMap {
    let details = error.diagnostics().iter().map(|item| Json::Object(item.as_payload())).collect();
    Reply::refused(vec![
        ("status", "rejected".into()),
        ("code", error.code().unwrap_or("command_rejected").into()),
        ("message", error.message().into()),
        ("validation_errors", Json::Array(details)),
    ])
    .into_map()
}

/// A Ruleset tool that takes no arguments.
fn no_arguments(
    name: &str,
    run: impl Fn(NoArguments) -> Result<Json, String> + Send + Sync + 'static,
) -> CodedResult<ToolSpec> {
    ToolSpec::typed(
        super::context::exported_definition(name),
        &[ToolsetName::BUILDER_TOOLS],
        "builder_tool_parameters_invalid",
        run,
    )
}

/// `except AuthorityError as error: return ruleset_validation_failure(error)`; any other
/// exception escapes the handler, as the tool's error.
fn refused_or_raised(error: DomainError) -> Result<Json, String> {
    if is_authority_error(error.python_class()) {
        Ok(Json::Object(ruleset_validation_failure(&error)))
    } else {
        Err(error.message().to_owned())
    }
}

/// `check(params, context)`: the draft through materialization, archive admission, the runtime
/// checks and the authoring corrections; the closure identity when all pass, with what its author
/// should know of it all the same.
fn check_draft(workspace: &Path) -> Result<(String, Vec<Json>), DomainError> {
    let materialized = materialize_ruleset_draft(workspace)?;
    let admitted = admit_package_archive(&materialized.archive)?;
    validate_admitted_package_runtimes(&admitted)?;
    validate_admitted_package_authoring(&admitted)?;
    let warnings = draft_warnings(&admitted).iter().map(|item| Json::Object(item.as_payload())).collect();
    Ok((materialized.closure_sha256, warnings))
}

/// `ruleset_draft_check_tool(workspace)`: check the fixed Ruleset draft without exporting,
/// installing or modifying its files.
pub fn ruleset_draft_check_tool(workspace: &Path) -> CodedResult<ToolSpec> {
    let workspace = workspace.to_path_buf();
    let check = move |NoArguments {}| match check_draft(&workspace) {
        Ok((closure_sha256, warnings)) => {
            let mut fields = vec![
                ("status", "valid_draft".into()),
                ("closure_sha256", closure_sha256.into()),
                ("checked", serde_json::json!(["source", "package", "references", "runtime"])),
                ("published", false.into()),
                (
                    "message",
                    "The draft passes package and runtime admission. It remains in the workspace. \
                     This check does not test gameplay sequences."
                        .into(),
                ),
            ];
            if !warnings.is_empty() {
                fields.push(("warnings", Json::Array(warnings)));
            }
            Ok(Reply::done(fields).into())
        }
        Err(error) => refused_or_raised(error),
    };
    no_arguments("check_ruleset_draft", check)
}

/// Run the current draft's saved cases. Edits need a fresh run of the new archive.
///
/// `worker` is the worker command, this executable in its worker mode when `None`.
pub fn ruleset_test_tool(
    workspace: &Path,
    cancelled: Cancelled,
    worker: Option<WorkerCommand>,
) -> CodedResult<ToolSpec> {
    let workspace: PathBuf = workspace.to_path_buf();
    let run = move |NoArguments {}| {
        let materialized = match materialize_ruleset_draft(&workspace) {
            Ok(materialized) => materialized,
            Err(error) => return refused_or_raised(error),
        };
        let worker = match &worker {
            Some(worker) => worker.clone(),
            None => WorkerCommand::current().map_err(|error| error.to_string())?,
        };
        let cancelled = Arc::clone(&cancelled);
        let check_cancelled = move || cancelled();
        let mut result = match run_ruleset_tests_with(
            &worker,
            &materialized.archive,
            TEST_TIMEOUT_SECONDS,
            Some(&check_cancelled as &dyn Fn() -> bool),
        ) {
            Ok(result) => result,
            Err(error) => return refused_or_raised(error),
        };
        let scenarios = result.get("scenarios").and_then(Json::as_array).map_or(&[][..], Vec::as_slice);
        let total = scenarios.len();
        let passed = scenarios
            .iter()
            .filter(|item| item.get("status").and_then(Json::as_str) == Some("passed"))
            .count();
        let success = result.get("status").and_then(Json::as_str) == Some("passed");
        // `{**result, "success": ..., ...}`: a key the result already has keeps its place.
        result.insert("success".into(), Json::Bool(success));
        result.insert("published".into(), Json::Bool(false));
        result.insert(
            "summary".into(),
            serde_json::json!({"passed": passed, "total": total, "failed": total - passed}),
        );
        result.insert(
            "message".into(),
            "Saved scenarios ran through the campaign loop in disposable state. Inspect failures and coverage \
             before declaring the Ruleset ready. The draft remains editable; no library or campaign was changed."
                .into(),
        );
        Ok(Json::Object(result))
    };
    no_arguments("test_ruleset_draft", run)
}

/// The owner's candidate publication: the archive, its install id and its expected closure hash.
pub type RulesetPublisher = Arc<dyn Fn(&[u8], &str, &str) -> Result<JsonMap, DomainError> + Send + Sync>;

fn rejected_code(code: &str) -> Json {
    Reply::refused(vec![("status", "rejected".into()), ("code", code.into())]).into()
}

/// `publish(params, context)`'s body inside its `try`.
fn publish_draft(
    workspace: &Path,
    session_id: &str,
    publisher: &RulesetPublisher,
    cancelled: &Cancelled,
    worker: Option<&WorkerCommand>,
) -> Result<Json, DomainError> {
    let materialized = materialize_ruleset_draft(workspace)?;
    let admitted = admit_package_archive(&materialized.archive)?;
    validate_admitted_package_runtimes(&admitted)?;
    validate_admitted_package_authoring(&admitted)?;
    let worker = match worker {
        Some(worker) => worker.clone(),
        None => WorkerCommand::current()
            .map_err(|error| DomainError::uncaught("RuntimeError", error.to_string()))?,
    };
    let check_cancelled = || cancelled();
    let tests = run_ruleset_tests_with(
        &worker,
        &materialized.archive,
        TEST_TIMEOUT_SECONDS,
        Some(&check_cancelled as &dyn Fn() -> bool),
    )?;
    if tests.get("status").and_then(Json::as_str) != Some("passed") || cancelled() {
        return Ok(Reply::refused(vec![
            ("status", "rejected".into()),
            ("code", "builder_ruleset_tests_not_ready".into()),
            ("message", "Ruleset tests are unfinished or failing. Draft preserved.".into()),
            ("tests", Json::Object(tests)),
        ])
        .into());
    }
    if tests.get("closure_sha256") != Some(&Json::from(materialized.closure_sha256.as_str())) {
        return Ok(rejected_code("builder_ruleset_test_identity_mismatch"));
    }
    let install_id = ruleset_install_id(session_id, &materialized.closure_sha256);
    let result = publisher(&materialized.archive, &install_id, &materialized.closure_sha256)?;
    let artifact_path = export_ruleset_candidate(workspace, &materialized)?;
    // The publisher's result, then where the candidate went and its tests; a key the result
    // already has keeps its place.
    let mut answer = result;
    answer.insert("artifact_path".into(), Json::from(artifact_path));
    answer.insert("tests".into(), Json::Object(tests));
    Ok(Reply::Done(answer).into())
}

/// Publish the draft as a non-active candidate once its saved tests pass on that exact closure.
pub fn ruleset_candidate_tool(
    workspace: &Path,
    session_id: &str,
    publisher: RulesetPublisher,
    cancelled: Cancelled,
    worker: Option<WorkerCommand>,
) -> CodedResult<ToolSpec> {
    let (workspace, session_id) = (workspace.to_path_buf(), session_id.to_owned());
    let handler: ToolHandler = Arc::new(move |params: &JsonMap| {
        if !params.is_empty() {
            return Ok(rejected_code("builder_tool_parameters_invalid"));
        }
        match publish_draft(&workspace, &session_id, &publisher, &cancelled, worker.as_ref()) {
            Ok(answer) => Ok(answer),
            Err(error) if is_authority_error(error.python_class()) => {
                Ok(Json::Object(ruleset_validation_failure(&error)))
            }
            // `except Exception`.
            Err(_) => Ok(rejected_code("builder_package_invalid")),
        }
    });
    Ok(ToolSpec::from_openai_schema(
        super::context::exported_definition("publish_ruleset_candidate"),
        handler,
        &[ToolsetName::BUILDER_TOOLS],
    )?
    .refusing_arguments_as("builder_tool_parameters_invalid"))
}
