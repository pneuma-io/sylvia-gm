//! The tools of a Builder chat repairing a saved campaign (`docs/design/campaign-repair.md`
//! section 4). Builder edits the repair folder with the ordinary file tools; these run Sylvia's
//! own check on it:
//!
//! - `check_campaign_repair` packs the folder, admits it and opens it as the app would, and
//!   reports `passes` or each problem at its file, line and column.
//! - `propose_campaign_repair { summary }` runs the same check and, when it passes, answers with
//!   the rows the repair changes for the player's review. It never changes the campaign: only the
//!   player's confirmation does.
//! - `drop_private_records { lines }` removes damaged rows of the GM's private records, which sit
//!   outside the workspace and can't be edited, then checks again.
//!
//! Arguments and replies are serde types, parsed and written at the tool boundary.

use super::context::exported_definition;
use super::tools::{ToolHandler, ToolSpec, ToolsetName};
use crate::tool_reply::Reply;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use sylvia_app::campaign_repair::{
    CampaignRepairCheck, CheckStatus, DropRefused, DroppedRecord, RepairChange, RepairChanges, RepairCheck,
};
use sylvia_app::campaign_repair_apply::RepairProposal;
use sylvia_base::{CodedResult, Json};

/// The check of this chat's repair folder.
pub type CheckRun = Arc<dyn Fn() -> Result<RepairCheck, String> + Send + Sync>;
/// The rows this chat's repair folder changes against the original export.
pub type ChangesRun = Arc<dyn Fn() -> Result<RepairChanges, String> + Send + Sync>;
/// Drop these lines of the repair's copy of the GM's private records.
pub type DropRun = Arc<dyn Fn(&[u64]) -> Result<Vec<DroppedRecord>, DropRefused> + Send + Sync>;
/// Save a passing proposal for the player to apply.
pub type ProposeRun = Arc<dyn Fn(&RepairProposal) -> Result<(), String> + Send + Sync>;

/// What the repair chat's tools run.
pub struct RepairRuns {
    pub check: CheckRun,
    pub changes: ChangesRun,
    pub drop: DropRun,
    pub propose: ProposeRun,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckCampaignRepair {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposeCampaignRepair {
    summary: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DropPrivateRecords {
    lines: Vec<u64>,
}

/// `drop_private_records`'s reply: what went, then a fresh check.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct DroppedPrivateRecords {
    dropped: Vec<DroppedRecord>,
    #[serde(flatten)]
    check: CampaignRepairCheck,
}

/// `propose_campaign_repair`'s reply: the check, and when it passes, the rows the player reviews.
/// `success` says whether the proposal was made.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct CampaignRepairProposal {
    summary: String,
    #[serde(flatten)]
    check: CampaignRepairCheck,
    changes: Vec<RepairChange>,
    /// Saved records the pack only rewrote in the standard form, their contents the same.
    rewritten_in_standard_form: usize,
    /// That count in one plain line for the player, when there are any.
    #[serde(skip_serializing_if = "Option::is_none")]
    rewritten_note: Option<String>,
}

/// A reply as the model reads it: `success`, then the reply's own fields.
#[derive(Serialize)]
struct Answer<T: Serialize> {
    success: bool,
    #[serde(flatten)]
    reply: T,
}

fn answer<T: Serialize>(success: bool, reply: T) -> Result<Json, String> {
    serde_json::to_value(Answer { success, reply }).map_err(|error| error.to_string())
}

/// The arguments as `T`, or the refusal the model reads when they don't fit.
fn arguments<T: DeserializeOwned>(params: Json) -> Result<T, Json> {
    serde_json::from_value(params)
        .map_err(|error| Json::from(Reply::coded("builder_tool_parameters_invalid", error.to_string())))
}

/// The repair chat's tools.
pub fn campaign_repair_tools(runs: RepairRuns) -> CodedResult<Vec<ToolSpec>> {
    let RepairRuns { check, changes, drop, propose } = runs;
    let dropping: ToolHandler = {
        let check = Arc::clone(&check);
        Arc::new(move |params| {
            let DropPrivateRecords { lines } = match arguments(Json::from(params.clone())) {
                Ok(arguments) => arguments,
                Err(refused) => return Ok(refused),
            };
            if lines.is_empty() {
                return Ok(Json::from(Reply::coded(
                    "builder_tool_parameters_invalid",
                    "lines names at least one private record line",
                )));
            }
            let dropped = match drop(&lines) {
                Ok(dropped) => dropped,
                Err(DropRefused::NoSuchLines(missing)) => {
                    let missing: Vec<String> = missing.iter().map(u64::to_string).collect();
                    return Ok(Json::from(Reply::coded(
                        "private_record_line_missing",
                        format!(
                            "The GM's private records have no line {}; nothing was dropped",
                            missing.join(", ")
                        ),
                    )));
                }
                Err(DropRefused::Copy(error)) => return Err(error.to_string()),
            };
            answer(true, DroppedPrivateRecords { dropped, check: CampaignRepairCheck::from(&check()?) })
        })
    };
    let checking: ToolHandler = {
        let check = Arc::clone(&check);
        Arc::new(move |params| {
            if let Err(refused) = arguments::<CheckCampaignRepair>(Json::from(params.clone())) {
                return Ok(refused);
            }
            let result = CampaignRepairCheck::from(&check()?);
            answer(result.status == CheckStatus::Passes, result)
        })
    };
    let proposing: ToolHandler = Arc::new(move |params| {
        let ProposeCampaignRepair { summary } = match arguments(Json::from(params.clone())) {
            Ok(arguments) => arguments,
            Err(refused) => return Ok(refused),
        };
        if summary.trim().is_empty() {
            return Ok(Json::from(Reply::coded(
                "builder_tool_parameters_invalid",
                "summary says what the repair changes and why",
            )));
        }
        let checked = check()?;
        let result = CampaignRepairCheck::from(&checked);
        let passes = result.status == CheckStatus::Passes;
        let changes = if passes { changes()? } else { RepairChanges::default() };
        if passes {
            // What the player applies is exactly the copy this check packed.
            let archive_sha256 = checked.archive_sha256.clone().ok_or("the check packed no archive")?;
            propose(&RepairProposal { summary: summary.clone(), archive_sha256 })?;
        }
        let rewritten_note = changes.rewritten_note();
        answer(
            passes,
            CampaignRepairProposal {
                summary,
                check: result,
                changes: changes.rows,
                rewritten_in_standard_form: changes.rewritten,
                rewritten_note,
            },
        )
    });
    let tool = |name: &str, handler: ToolHandler| {
        ToolSpec::from_openai_schema(exported_definition(name), handler, &[ToolsetName::BUILDER_TOOLS])
    };
    Ok(vec![
        tool("check_campaign_repair", checking)?,
        tool("propose_campaign_repair", proposing)?,
        tool("drop_private_records", dropping)?,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use sylvia_app::campaign_repair::{CheckStage, RepairLocation, RepairProblem, RowChange};

    fn broken() -> RepairCheck {
        RepairCheck {
            problems: vec![RepairProblem {
                stage: CheckStage::Admission,
                code: "portable_export_invalid_package_graph".into(),
                message: "The lock doesn't match".into(),
                diagnostics: Vec::new(),
                record: None,
                location: Some(RepairLocation {
                    file: "authority/campaign_lock_memberships.jsonl".into(),
                    line: 1,
                    column: Some("content_sha256".into()),
                    path: None,
                }),
            }],
            archive_sha256: Some("b".repeat(64)),
        }
    }

    fn passing() -> RepairCheck {
        RepairCheck { archive_sha256: Some("a".repeat(64)), ..RepairCheck::default() }
    }

    fn repair_tools(check: RepairCheck) -> Vec<ToolSpec> {
        repair_tools_saving(check, Arc::default())
    }

    /// The tools, with each saved proposal kept in `saved`.
    fn repair_tools_saving(
        check: RepairCheck,
        saved: Arc<std::sync::Mutex<Vec<RepairProposal>>>,
    ) -> Vec<ToolSpec> {
        let changes: ChangesRun = Arc::new(|| {
            Ok(RepairChanges {
                rewritten: 2,
                rows: vec![RepairChange {
                    table: "campaign_state",
                    key: vec![json!("campaign-story")],
                    change: RowChange::Changed { columns: vec!["value_json".into()] },
                }],
            })
        });
        let drop: DropRun = Arc::new(|lines| match lines {
            [3] => Ok(vec![DroppedRecord {
                line: 3,
                key: vec![json!("session-dm"), json!("attempt-1"), json!(0)],
            }]),
            _ => Err(DropRefused::NoSuchLines(lines.to_vec())),
        });
        let propose: ProposeRun = Arc::new(move |proposal| {
            saved.lock().unwrap().push(proposal.clone());
            Ok(())
        });
        campaign_repair_tools(RepairRuns {
            check: Arc::new(move || Ok(check.clone())),
            changes,
            drop,
            propose,
        })
        .unwrap()
    }

    fn call(tool: &ToolSpec, params: Json) -> Json {
        (tool.handler)(&serde_json::from_value(params).unwrap()).unwrap()
    }

    #[test]
    fn the_check_reports_success_first_then_each_problem_at_its_place() {
        let tools = repair_tools(broken());
        assert_eq!(
            tools.iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>(),
            ["check_campaign_repair", "propose_campaign_repair", "drop_private_records"]
        );
        let reply = call(&tools[0], json!({}));
        assert_eq!(reply.as_object().unwrap().keys().next().map(String::as_str), Some("success"));
        assert_eq!(reply["success"], false);
        assert_eq!(reply["status"], "fails");
        assert_eq!(reply["checks_run"], json!(["pack", "admission"]));
        assert_eq!(reply["problems"][0]["file"], "authority/campaign_lock_memberships.jsonl");
        assert_eq!(reply["problems"][0]["line"], 1);
        assert_eq!(reply["problems"][0]["column"], "content_sha256");
        let passing = call(&repair_tools(passing())[0], json!({}));
        assert_eq!((passing["success"].clone(), passing["status"].clone()), (json!(true), json!("passes")));
    }

    #[test]
    fn a_failing_repair_is_not_proposed() {
        let saved = Arc::default();
        let reply =
            call(&repair_tools_saving(broken(), Arc::clone(&saved))[1], json!({"summary": "Fixed the lock"}));
        assert!(saved.lock().unwrap().is_empty(), "a failing repair saves no proposal");
        assert_eq!(reply["success"], false);
        assert_eq!(reply["status"], "fails");
        assert_eq!(reply["changes"], json!([]));
        assert_eq!(reply.get("rewritten_note"), None);
        assert_eq!(reply["problems"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_passing_repair_is_proposed_with_its_changed_rows() {
        let saved = Arc::default();
        let reply = call(
            &repair_tools_saving(passing(), Arc::clone(&saved))[1],
            json!({"summary": "Fixed the state value"}),
        );
        assert_eq!(
            *saved.lock().unwrap(),
            vec![RepairProposal { summary: "Fixed the state value".into(), archive_sha256: "a".repeat(64) }],
            "the proposal is saved with the exact copy it checked"
        );
        assert_eq!(reply["success"], true);
        assert_eq!(reply["status"], "passes");
        assert_eq!(reply["summary"], "Fixed the state value");
        assert_eq!(reply["rewritten_in_standard_form"], 2);
        assert_eq!(
            reply["rewritten_note"],
            "2 saved records were rewritten in the standard form; their contents are the same"
        );
        assert_eq!(
            reply["changes"],
            json!([{"table": "campaign_state", "key": ["campaign-story"], "change": "changed", "columns": ["value_json"]}])
        );
    }

    #[test]
    fn arguments_outside_the_schema_are_refused() {
        let tools = repair_tools(passing());
        for (tool, params) in [
            (&tools[0], json!({"path": "x"})),
            (&tools[1], json!({})),
            (&tools[1], json!({"summary": "x", "extra": 1})),
            (&tools[1], json!({"summary": "  "})),
        ] {
            let reply = call(tool, params.clone());
            assert_eq!(reply["success"], false, "{params}");
            assert_eq!(reply["error_code"], "builder_tool_parameters_invalid", "{params}");
        }
    }

    #[test]
    fn dropping_a_private_record_says_what_went_and_checks_again() {
        let tools = repair_tools(passing());
        let reply = call(&tools[2], json!({"lines": [3]}));
        assert_eq!(reply["success"], true);
        assert_eq!(reply["dropped"], json!([{"line": 3, "key": ["session-dm", "attempt-1", 0]}]));
        assert_eq!(reply["status"], "passes");
        let missing = call(&tools[2], json!({"lines": [9, 12]}));
        assert_eq!(missing["success"], false);
        assert_eq!(missing["error_code"], "private_record_line_missing");
        assert_eq!(missing["error"], "The GM's private records have no line 9, 12; nothing was dropped");
        for params in [json!({"lines": []}), json!({}), json!({"lines": ["3"]})] {
            let refused = call(&tools[2], params.clone());
            assert_eq!(refused["error_code"], "builder_tool_parameters_invalid", "{params}");
        }
    }
}
