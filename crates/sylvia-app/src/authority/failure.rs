//! What can go wrong on the store thread while a player's press is read or run. It is a file of its
//! own so that a part that only reports a failure needn't import the whole action path.

use sylvia_domain::DomainError;
use sylvia_store::StoreError;

/// A failure on the store thread: the domain's error unchanged, or a store failure.
pub(super) enum Failure {
    Domain(DomainError),
    Store(StoreError),
}

impl From<DomainError> for Failure {
    fn from(error: DomainError) -> Self {
        Self::Domain(error)
    }
}

impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}
