//! The model's consecutive mistakes in one GM turn, and what happens at the limit.
//!
//! Each correction round counts one mistake, and a round that makes progress clears the count.
//! The third mistake in a row stops the turn and asks the player whether to keep trying, as
//! Cline does (`CLI_DEFAULT_MAX_CONSECUTIVE_MISTAKES = 3` and `MistakeTracker`, cline/cline
//! 1abc0b82). Retry starts the turn again with a clear count; leaving it keeps what is saved.

use serde_json::json;
use sylvia_base::CodedError;

/// The mistakes in a row that stop the turn and ask the player.
pub const MISTAKE_LIMIT: i64 = 3;

/// What the model got wrong in one round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mistake {
    EmptyReply,
    RepeatedResponse,
    ProseInsteadOfToolCall,
    PrivatePlanning,
    CampaignFileUnsettled,
    RejectedCall,
    RulesetFailure,
    AbandonedCorrection,
    ToolSyntaxAsText,
    UncallableTool,
}

impl Mistake {
    /// The mistake in the player's words.
    pub fn describe(self) -> &'static str {
        match self {
            Self::EmptyReply => "it replied with nothing",
            Self::RepeatedResponse => "it repeated its previous answer",
            Self::ProseInsteadOfToolCall => "it wrote prose where the rules needed a tool call",
            Self::PrivatePlanning => "it wrote its private planning instead of the scene",
            Self::CampaignFileUnsettled => "it did not update the Campaign File",
            Self::RejectedCall => "the rules rejected its tool call",
            Self::RulesetFailure => {
                "the Ruleset could not complete its tool call, which may be a fault in the Ruleset"
            }
            Self::AbandonedCorrection => "it did not correct a rejected tool call",
            Self::ToolSyntaxAsText => "it wrote a tool call as text instead of making it",
            Self::UncallableTool => "it called a tool where none could be called",
        }
    }

    /// The mistake's stable name, saved with the stopped turn for the player's question.
    pub fn name(self) -> &'static str {
        match self {
            Self::EmptyReply => "empty_reply",
            Self::RepeatedResponse => "repeated_response",
            Self::ProseInsteadOfToolCall => "prose_instead_of_tool_call",
            Self::PrivatePlanning => "private_planning",
            Self::CampaignFileUnsettled => "campaign_file_unsettled",
            Self::RejectedCall => "rejected_call",
            Self::RulesetFailure => "ruleset_failure",
            Self::AbandonedCorrection => "abandoned_correction",
            Self::ToolSyntaxAsText => "tool_syntax_as_text",
            Self::UncallableTool => "uncallable_tool",
        }
    }
}

/// The count of mistakes in a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mistakes {
    in_a_row: i64,
}

/// What a recorded mistake leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterMistake {
    /// Correct it: this is correction `attempt` of [`CORRECTIONS`].
    Correct { attempt: i64 },
    /// The limit: ask the player.
    AskPlayer,
}

/// The corrections a turn makes before the limit.
pub const CORRECTIONS: i64 = MISTAKE_LIMIT - 1;

impl Mistakes {
    /// Count one mistake.
    pub fn record(&mut self) -> AfterMistake {
        self.in_a_row += 1;
        if self.in_a_row >= MISTAKE_LIMIT {
            AfterMistake::AskPlayer
        } else {
            AfterMistake::Correct { attempt: self.in_a_row }
        }
    }

    /// A round that made progress.
    pub fn clear(&mut self) {
        self.in_a_row = 0;
    }

    /// The mistakes in a row so far.
    pub fn in_a_row(self) -> i64 {
        self.in_a_row
    }
}

/// The code of a turn that stopped to ask the player.
pub const ASKS_THE_PLAYER: &str = "provider_turn_needs_player";

/// The turn's ending at the limit. Its diagnostic names the last mistake, which the stopped turn
/// keeps so the player's question can say what went wrong.
pub fn ask_player(mistake: Mistake) -> CodedError {
    let mut error = CodedError::new(
        ASKS_THE_PLAYER,
        format!(
            "The model made {MISTAKE_LIMIT} mistakes in a row on this turn (the last time, {}). \
             Retry to let it keep trying, or leave the turn here: everything already saved stays saved.",
            mistake.describe()
        ),
    )
    .with_error_type("CommandRejected");
    error.diagnostics.push(json!({"mistake": mistake.name(), "in_a_row": MISTAKE_LIMIT}));
    error
}

/// The last mistake named by a turn that stopped to ask the player.
pub fn asked_player_about(error: &CodedError) -> Option<&str> {
    if error.code != ASKS_THE_PLAYER {
        return None;
    }
    error.diagnostics.iter().find_map(|diagnostic| diagnostic.get("mistake")?.as_str())
}
