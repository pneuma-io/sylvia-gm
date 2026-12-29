//! Command handlers, one module per topic. Each reads the request's parameters, calls the
//! service operation that answers it, and returns the reply's result. The player's own commands
//! are in `sylvia_commands`, which every host answers them with.

pub mod builder;
pub mod campaigns;
pub mod character_chat;
pub mod import_review;
pub mod packages;
pub mod provider_config;
pub mod providers;
pub mod sessions;

pub use sylvia_commands::params;

/// Held around a command's direct store reads; refused with `internal_error` once the owner is
/// closing.
pub(crate) fn operation(
    ctx: &crate::dispatch_types::DispatchContext,
) -> sylvia_base::CodedResult<sylvia_store::owner_lifecycle::OperationGuard> {
    ctx.operation()
}
