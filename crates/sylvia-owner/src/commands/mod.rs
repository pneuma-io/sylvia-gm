//! Command handlers, one module per topic. Each reads the request's parameters, calls the
//! service operation that answers it, and returns the reply's result.

pub mod actions;
pub mod builder;
pub mod campaigns;
pub mod character_chat;
pub mod packages;
pub mod params;
pub mod portraits;
pub mod provider_config;
pub mod providers;
pub mod sessions;

/// Held around a command's direct store reads; refused with `internal_error` once the owner is
/// closing.
pub(crate) fn operation(
    ctx: &crate::dispatch_types::DispatchContext,
) -> sylvia_base::CodedResult<sylvia_store::owner_lifecycle::OperationGuard> {
    ctx.store.operation().map_err(params::store_error)
}
