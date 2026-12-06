//! The Ruleset validators: `runtime/_schema_validator.py`, `runtime/_parameter_declarations.py`
//! and `runtime/_authoring_shape.py`, over YAML-loaded data (`sylvia_base::yaml::Data`).

pub mod action_guarantees;
pub mod authoring_shape;
pub mod data_ops;
pub mod model;
pub mod parameter_declarations;
pub mod runtime_tables;
pub mod schema_validator;

pub use parameter_declarations::{resolve_parameter_declarations, ParameterDeclarationError};
pub use schema_validator::{
    validate_effects, validate_parameter_declarations, validate_ruleset, validate_ruleset_data,
    RulesetTextError,
};
