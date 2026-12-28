//! The player's commands, answered the same way by every host: the desktop's owner process, the
//! WebUI beside it, and a browser page that holds the engine itself.
//!
//! Each command reads the request's parameters, calls the service operation that answers it and
//! returns the reply's result. [`answer`] routes a command to its handler. Nothing here may need
//! what a page can't have: a network, a provider, a process, a lease or an agent session. Those
//! commands stay in `sylvia-owner`.

#![warn(unreachable_pub)]

pub mod actions;
pub mod campaign_reads;
pub mod owner_json;
pub mod page_params;
pub mod params;
pub mod portraits;
pub mod session_reads;

use params::parse;
use std::sync::Arc;
use sylvia_app::bundled_packages::BundledPackages;
use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_store::StoreHandle;

/// What a command runs on.
#[derive(Clone)]
pub struct CommandHost {
    /// Whose store it is.
    pub owner_id: String,
    pub store: StoreHandle,
    /// The folder the player's saved characters are in, for their pictures. `None` where a player
    /// has none, as in the Combat Lab's page: the commands then look in no folder.
    pub saved_characters: Option<Arc<std::path::Path>>,
    /// The bundled package sources (the shipped Ruleset, Setting, Plan and archives).
    pub bundled: Arc<BundledPackages>,
}

impl CommandHost {
    /// Held around a command's direct store reads; refused with `internal_error` once the store is
    /// closing.
    pub fn operation(&self) -> CodedResult<sylvia_store::owner_lifecycle::OperationGuard> {
        self.store.operation().map_err(params::store_error)
    }
}

macro_rules! player_commands {
    ($($command:ident = $name:literal,)*) => {
        /// A command this crate answers.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum PlayerCommand {
            $($command,)*
        }

        impl PlayerCommand {
            pub const ALL: &'static [Self] = &[$(Self::$command,)*];

            /// The method a request names it by.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$command => $name,)*
                }
            }

            pub fn parse(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|command| command.name() == name)
            }
        }
    };
}

player_commands! {
    CampaignIndex = "campaign_index",
    Snapshot = "snapshot",
    DisplaySnapshot = "display_snapshot",
    PlayerProjection = "player_projection",
    PlayerProjectionPage = "player_projection_page",
    PlayerProjectionUpdate = "player_projection_update",
    CampaignPanels = "campaign_panels",
    CampaignPortraits = "campaign_portraits",
    PortraitImage = "portrait_image",
    ActionSequence = "action_sequence",
    ComposeActionSequence = "compose_action_sequence",
    ExecuteActionSequence = "execute_action_sequence",
    PlayerOptions = "player_options",
    PlayerActionAvailability = "player_action_availability",
    CharacterOffer = "character_offer",
    ExecutePlayerAction = "execute_player_action",
    PreviewPlayerAction = "preview_player_action",
    ExecutePanelAction = "execute_panel_action",
    PreviewPanelAction = "preview_panel_action",
    PanelActionReceipt = "panel_action_receipt",
    ExecuteAction = "execute_action",
    ResolveMechanicsChoice = "resolve_mechanics_choice",
    SetMechanicsChoiceAside = "set_mechanics_choice_aside",
    OpenTurn = "open_turn",
    CompleteTurn = "complete_turn",
    RetryableInterruption = "retryable_interruption",
}

/// Answer one command.
pub async fn answer(context: &CommandHost, command: PlayerCommand, params: &JsonMap) -> CodedResult<Json> {
    use PlayerCommand as C;
    match command {
        C::CampaignIndex => campaign_reads::handle_campaign_index(context).await,
        C::Snapshot => campaign_reads::handle_snapshot(context, parse(params)?, false).await,
        C::DisplaySnapshot => campaign_reads::handle_snapshot(context, parse(params)?, true).await,
        C::PlayerProjection => campaign_reads::handle_player_projection(context, parse(params)?).await,
        C::PlayerProjectionPage => {
            campaign_reads::handle_player_projection_page(context, parse(params)?).await
        }
        C::PlayerProjectionUpdate => {
            campaign_reads::handle_player_projection_update(context, parse(params)?).await
        }
        C::CampaignPanels => actions::handle_campaign_panels(context, parse(params)?).await,
        C::CampaignPortraits => portraits::handle_campaign_portraits(context, parse(params)?).await,
        C::PortraitImage => portraits::handle_portrait_image(context, parse(params)?).await,
        C::ActionSequence => actions::handle_action_sequence(context, parse(params)?).await,
        C::ComposeActionSequence => actions::handle_compose_action_sequence(context, parse(params)?).await,
        C::ExecuteActionSequence => actions::handle_execute_action_sequence(context, parse(params)?).await,
        C::PlayerOptions => actions::handle_player_options(context, parse(params)?).await,
        C::PlayerActionAvailability => {
            actions::handle_player_action_availability(context, parse(params)?).await
        }
        C::CharacterOffer => actions::handle_character_offer(context, parse(params)?).await,
        C::ExecutePlayerAction => actions::handle_execute_player_action(context, parse(params)?, false).await,
        C::PreviewPlayerAction => actions::handle_execute_player_action(context, parse(params)?, true).await,
        C::PreviewPanelAction => {
            actions::handle_panel_action(context, parse(params)?, actions::PanelMode::Preview).await
        }
        C::ExecutePanelAction => {
            let action = parse(params)?;
            let confirmation = parse(params)?;
            actions::handle_panel_action(context, action, actions::PanelMode::Execute(confirmation)).await
        }
        C::PanelActionReceipt => actions::handle_panel_action_receipt(context, parse(params)?).await,
        C::ExecuteAction => actions::handle_execute_action(context, parse(params)?).await,
        C::ResolveMechanicsChoice => actions::handle_resolve_mechanics_choice(context, parse(params)?).await,
        C::SetMechanicsChoiceAside => {
            actions::handle_set_mechanics_choice_aside(context, parse(params)?).await
        }
        C::OpenTurn => actions::handle_open_turn(context, parse(params)?).await,
        C::CompleteTurn => actions::handle_complete_turn(context, parse(params)?).await,
        C::RetryableInterruption => actions::handle_retryable_interruption(context, parse(params)?).await,
    }
}
