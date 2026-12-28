//! The Ruleset validators, over YAML-loaded data (`sylvia_base::yaml::Data`).

pub mod action_guarantees;
pub mod authoring_shape;
pub mod character_building;
pub mod character_features;
pub mod data_ops;
pub mod expression_names;
pub mod feature_uses;
pub mod model;
pub mod parameter_declarations;
pub mod resources;
pub mod runtime_tables;
pub mod schema_validator;
pub mod state_draft;
pub mod state_kinds;

pub use parameter_declarations::{resolve_parameter_declarations, ParameterDeclarationError};
pub use schema_validator::{
    validate_effects, validate_parameter_declarations, validate_ruleset, validate_ruleset_data,
    validate_ruleset_problems, RulesetProblem, RulesetTextError,
};
