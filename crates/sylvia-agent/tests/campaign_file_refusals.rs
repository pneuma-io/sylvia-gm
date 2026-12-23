//! What the Game Master is told when the Ruleset refuses a Campaign File change.

use serde_json::{json, Value as J};
use sylvia_agent::owner_port::AuthorityRefusal;
use sylvia_agent::provider_turn::state::ProviderTurnState;
use sylvia_agent::provider_turn::tool_checks::record_campaign_file_rejection;
use sylvia_domain::error::{DomainError, MechanicsDetails, MechanicsValidationIssue};

const TOO_DEAR: &str = "Correct gave: 20 coins is more than she carries (15).";

/// The call's result after the Campaign File authority refuses it with `error`.
fn told(error: &DomainError) -> J {
    let mut state = ProviderTurnState::default();
    state.locals.assembly.call_id = "call-1".into();
    record_campaign_file_rejection(&mut state, AuthorityRefusal::of_domain(error).unwrap()).unwrap();
    assert!(state.locals.local_tool_failures.contains("call-1"), "the call still counts as refused");
    J::Object(state.locals.local_tool_results["call-1"].clone())
}

#[test]
fn a_change_the_rules_refuse_comes_back_with_their_reason() {
    let error = DomainError::ruleset_precondition_rejected(TOO_DEAR, &[]).unwrap();
    let result = told(&error);
    assert_eq!(result["reason"], json!(TOO_DEAR));
    assert_eq!(result["state_changed"], json!(false));
    assert!(result.get("reasons").is_none(), "one reason is said once");
}

#[test]
fn every_reason_the_rules_give_is_passed_on() {
    let second = "Correct received: she can carry no more.";
    let error = DomainError::ruleset_precondition_rejected(TOO_DEAR, &[second.to_owned()]).unwrap();
    assert_eq!(told(&error)["reasons"], json!([TOO_DEAR, second]));
}

/// Issues name each field and what is wrong with it, so the general message adds nothing.
#[test]
fn a_change_with_field_issues_is_explained_by_them() {
    let issue =
        MechanicsValidationIssue { path: "gave".into(), kind: "too_short".into(), ..Default::default() };
    let details = MechanicsDetails { validation_issues: vec![issue], ..Default::default() };
    let error =
        DomainError::mechanics_rejected("The update is invalid.", "campaign_file_update_invalid", details)
            .unwrap();
    let result = told(&error);
    assert!(result.get("reason").is_none());
    assert_eq!(result["validation"]["issues"][0]["path"], json!("gave"));
}
