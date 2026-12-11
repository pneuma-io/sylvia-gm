//! Content definitions and their validation.
//!
//! - [`catalog`]: the installed content definitions, as data.
//! - [`validation`]: authoring-format checks (`validate_content_shape`).
//! - [`schema`]: the JSON Schema Draft 2020-12 engine behind it, with `jsonschema`'s errors.
//! - [`pattern`]: the definitions' patterns, in the dialect their authors write.

pub mod catalog;
pub mod pattern;
pub mod schema;
pub mod validation;

pub use catalog::{get_content_definition, list_content_definitions};
pub use validation::{shape_diagnostics, validate_content_shape, ContentShapeError};

pub const RULESET_TESTS_PATH: &str = "tests/scenarios.json";
