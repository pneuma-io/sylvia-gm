//! Deterministic, ruleset-neutral spatial state and its admission.
//!
//! Scenes are JSON: an admitted scene keeps the caller's numbers as they were written (an
//! integer stays an integer, a float a float), and every bound is checked on their `f64`
//! values.

mod clearance;
mod convex;
mod engine;
mod kind;
mod mutation;
mod placement;
pub mod player_known;
mod query;
mod result;
mod scene;
mod session;

pub(crate) use engine::{grid_of, reach_fan};
pub use kind::QueryKind;
pub use mutation::{mutate_spatial_scene, AdmittedSpatialMutation};
pub use query::{admit_effect_area, admit_spatial_query, AdmittedSpatialQuery};
pub use result::{admit_spatial_result, AdmittedSpatialResult};
pub use scene::{admit_spatial_scene, AdmittedSpatialScene};
pub use session::SpatialEngine;

use sylvia_domain::error::DomainError;

pub const SPATIAL_ALGORITHM_VERSION: &str = "sylvia.spatial.supercover.v2";

/// A safe, classified rejection of spatial state, request or result, shown as
/// "{message} at {path}".
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message} at {path}")]
pub struct SpatialValidationError {
    /// The message before " at {path}".
    pub message: &'static str,
    pub code: &'static str,
    /// `$` or a `$...` path into the payload.
    pub path: String,
}

/// What spatial admission raises: its own refusal, or a failure it does not classify.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpatialError {
    #[error(transparent)]
    Validation(#[from] SpatialValidationError),
    /// A failure admission does not classify, such as reading a non-object entity footprint;
    /// recorded results keep its type and message.
    #[error("{message}")]
    Uncaught {
        /// The error type's name.
        error_type: &'static str,
        message: String,
    },
}

impl SpatialError {
    /// The refusal, when this is a `SpatialValidationError`.
    pub fn validation(&self) -> Option<&SpatialValidationError> {
        match self {
            Self::Validation(error) => Some(error),
            Self::Uncaught { .. } => None,
        }
    }
}

impl From<SpatialValidationError> for DomainError {
    /// As a validation error with no diagnostics.
    fn from(error: SpatialValidationError) -> Self {
        DomainError::Diagnosed {
            error_type: "SpatialValidationError",
            message: error.to_string(),
            diagnostics: Vec::new(),
        }
    }
}

impl From<SpatialError> for DomainError {
    fn from(error: SpatialError) -> Self {
        match error {
            SpatialError::Validation(error) => error.into(),
            SpatialError::Uncaught { error_type, message } => DomainError::Uncaught { error_type, message },
        }
    }
}

/// The engine's answer to an admitted query, before result admission and caching.
pub fn resolve_spatial_query(
    scene: &AdmittedSpatialScene,
    query: &AdmittedSpatialQuery,
) -> Result<sylvia_base::JsonMap, SpatialValidationError> {
    engine::resolve(&engine::compile(scene), query)
}
