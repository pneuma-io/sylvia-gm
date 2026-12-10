//! The GM turn's count of mistakes in a row: corrections, the limit, and the question the
//! player gets there.

use proptest::prelude::*;
use sylvia_agent::provider_turn::mistakes::{
    ask_player, asked_player_about, AfterMistake, Mistake, Mistakes, CORRECTIONS, MISTAKE_LIMIT,
};
use sylvia_base::CodedError;

#[test]
fn two_corrections_then_the_third_mistake_asks_the_player() {
    let mut mistakes = Mistakes::default();
    assert_eq!(mistakes.record(), AfterMistake::Correct { attempt: 1 });
    assert_eq!(mistakes.record(), AfterMistake::Correct { attempt: 2 });
    assert_eq!(mistakes.record(), AfterMistake::AskPlayer);
    assert_eq!(CORRECTIONS, 2);
    assert_eq!(MISTAKE_LIMIT, 3);
}

#[test]
fn progress_clears_the_count() {
    let mut mistakes = Mistakes::default();
    mistakes.record();
    mistakes.record();
    mistakes.clear();
    assert_eq!(mistakes.in_a_row(), 0);
    assert_eq!(mistakes.record(), AfterMistake::Correct { attempt: 1 });
}

#[test]
fn the_question_names_the_last_mistake_and_keeps_saved_work() {
    let error = ask_player(Mistake::ProseInsteadOfToolCall);
    assert_eq!(error.code, "provider_turn_needs_player");
    assert_eq!(error.error_type, Some("CommandRejected"));
    assert!(error.message.contains("3 mistakes in a row"), "{}", error.message);
    assert!(error.message.contains("prose where the rules needed a tool call"), "{}", error.message);
    assert!(error.message.contains("Retry"), "{}", error.message);
    assert!(error.message.contains("everything already saved stays saved"), "{}", error.message);
}

#[test]
fn a_ruleset_that_fails_is_not_called_a_rules_rejection() {
    let error = ask_player(Mistake::RulesetFailure);
    assert!(error.message.contains("the Ruleset could not complete its tool call"), "{}", error.message);
    assert!(!error.message.contains("the rules rejected"), "{}", error.message);
    assert_eq!(asked_player_about(&error), Some("ruleset_failure"));
    assert_eq!(asked_player_about(&ask_player(Mistake::RejectedCall)), Some("rejected_call"));
}

#[test]
fn only_a_turn_that_asked_the_player_names_a_mistake() {
    let mut other = CodedError::new("provider_unavailable", "gone");
    other.diagnostics.push(serde_json::json!({"mistake": "rejected_call"}));
    assert_eq!(asked_player_about(&other), None);
}

/// One round of a turn, as the count sees it.
#[derive(Debug, Clone)]
enum Round {
    Mistake(Mistake),
    Progress,
}

fn mistake() -> impl Strategy<Value = Mistake> {
    prop_oneof![
        Just(Mistake::EmptyReply),
        Just(Mistake::RepeatedResponse),
        Just(Mistake::ProseInsteadOfToolCall),
        Just(Mistake::PrivatePlanning),
        Just(Mistake::CampaignFileUnsettled),
        Just(Mistake::RejectedCall),
        Just(Mistake::RulesetFailure),
        Just(Mistake::AbandonedCorrection),
        Just(Mistake::ToolSyntaxAsText),
    ]
}

fn round() -> impl Strategy<Value = Round> {
    prop_oneof![3 => mistake().prop_map(Round::Mistake), 1 => Just(Round::Progress)]
}

proptest! {
    /// Against a plain model (the mistakes since the last progress): every mistake below the
    /// limit is corrected with its position in the run, the turn asks exactly at the limit naming
    /// the last mistake, and whatever the kinds, a run of corrections never exceeds
    /// [`CORRECTIONS`].
    #[test]
    fn the_count_follows_the_run_of_mistakes(rounds in prop::collection::vec(round(), 0..40)) {
        let mut mistakes = Mistakes::default();
        let mut run = 0;
        for round in rounds {
            match round {
                Round::Progress => {
                    mistakes.clear();
                    run = 0;
                }
                Round::Mistake(kind) => {
                    run += 1;
                    let after = mistakes.record();
                    if run >= MISTAKE_LIMIT {
                        prop_assert_eq!(after, AfterMistake::AskPlayer);
                        prop_assert!(ask_player(kind).message.contains(kind.describe()));
                        // The turn ends here; Retry starts a new turn with a clear count.
                        break;
                    }
                    prop_assert_eq!(after, AfterMistake::Correct { attempt: run });
                    prop_assert!(run <= CORRECTIONS);
                }
            }
            prop_assert_eq!(mistakes.in_a_row(), run);
        }
    }
}
