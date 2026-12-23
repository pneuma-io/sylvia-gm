//! What a version of a Ruleset may change about a character already saved: the one rule a rules
//! update is reviewed by and a character's later changes are accepted by.

use super::ParticipantArtifactDeclaration;
use crate::json_read::{same_object, same_optional_object, same_value};
use sylvia_base::Json;

impl ParticipantArtifactDeclaration {
    /// The optional state fields `later` adds for a character saved under this declaration, by
    /// name; none when it changes nothing a saved character depends on, and `None` when it changes
    /// anything else. Every saved field keeps its exact shape, the rest of the state schema
    /// (`required`, `additionalProperties` and any other key) is the same, no added field is
    /// required, and the sheet schema, calculations and validation are unchanged; only the schema
    /// hash, which is taken over them, differs. So a saved character still validates, and may
    /// record the added fields from now on.
    ///
    /// A character's sheet may change for as long as every version its campaign has moved through
    /// passes.
    pub fn fields_added_by<'a>(&self, later: &'a Self) -> Option<Vec<&'a str>> {
        let calculations = (&self.initial_state_calculations, &later.initial_state_calculations);
        if self.kind != later.kind
            || self.schema_id != later.schema_id
            || !same_object(&self.schema, &later.schema)
            || calculations.0.len() != calculations.1.len()
            || !calculations.0.iter().zip(calculations.1).all(|(a, b)| same_object(a, b))
            || !same_optional_object(
                self.initial_state_validation.as_ref(),
                later.initial_state_validation.as_ref(),
            )
        {
            return None;
        }
        if self.schema_sha256 == later.schema_sha256
            && same_optional_object(self.entity_state_schema.as_ref(), later.entity_state_schema.as_ref())
        {
            return Some(Vec::new());
        }
        let (before, after) = (self.entity_state_schema.as_ref()?, later.entity_state_schema.as_ref()?);
        let same_rest = before.len() == after.len()
            && before
                .iter()
                .filter(|(key, _)| key.as_str() != "properties")
                .all(|(key, value)| after.get(key).is_some_and(|other| same_value(value, other)));
        let saved = before.get("properties").and_then(Json::as_object)?;
        let now = after.get("properties").and_then(Json::as_object)?;
        if !same_rest
            || !saved.iter().all(|(name, shape)| now.get(name).is_some_and(|other| same_value(shape, other)))
        {
            return None;
        }
        let added: Vec<&str> =
            now.keys().filter(|name| !saved.contains_key(*name)).map(String::as_str).collect();
        let required = |name: &str| {
            after
                .get("required")
                .and_then(Json::as_array)
                .is_some_and(|names| names.iter().any(|item| item == name))
        };
        (!added.is_empty() && !added.iter().any(|name| required(name))).then_some(added)
    }
}

#[cfg(test)]
mod tests {
    use super::ParticipantArtifactDeclaration;
    use serde_json::{json, Value as Json};

    fn character(state: Json) -> ParticipantArtifactDeclaration {
        let object = |value: Json| value.as_object().unwrap().clone();
        ParticipantArtifactDeclaration::new(
            &json!("player_character"),
            &json!("test.player-character"),
            &json!("a".repeat(64)),
            object(json!({"type": "object", "properties": {"name": {"type": "string"}}})),
            Some(object(state)),
            vec![object(json!({"set": {"field": "hp", "value": "10"}}))],
            None,
        )
        .unwrap()
    }

    fn state(properties: Json, required: &[&str]) -> Json {
        json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
    }

    fn saved() -> Json {
        json!({"hp": {"type": "integer"}, "conditions": {"type": "array", "items": {"type": "string"}}})
    }

    fn with(name: &str, shape: Json) -> Json {
        let mut properties = saved();
        properties[name] = shape;
        properties
    }

    /// A new optional field in the saved state's schema is a reviewed change, named; the schema
    /// hash taken over it differs as it must.
    #[test]
    fn a_character_may_gain_an_optional_state_field() {
        let before = character(state(saved(), &["hp"]));
        let mut after = character(state(with("motto", json!({"type": "array"})), &["hp"]));
        after.schema_sha256 = "b".repeat(64);
        assert_eq!(before.fields_added_by(&after), Some(vec!["motto"]));
        assert_eq!(before.fields_added_by(&before), Some(vec![]), "nothing changed");
        assert_eq!(after.fields_added_by(&before), None, "a removed field is not reviewed");
    }

    /// Naming the kind that describes the entity in full changes no saved character and adds no
    /// field; what else a version changes is still compared.
    #[test]
    fn naming_the_entity_kind_changes_no_saved_character() {
        let before = character(state(saved(), &["hp"]));
        let named = |later: ParticipantArtifactDeclaration| later.with_entity_kind(Some("hero".into()));
        assert_eq!(before.fields_added_by(&named(before.clone())), Some(vec![]));
        let widened = named(character(state(with("motto", json!({"type": "string"})), &["hp"])));
        assert_eq!(before.fields_added_by(&widened), Some(vec!["motto"]));
        let retyped = named(character(state(with("hp", json!({"type": "number"})), &["hp"])));
        assert_eq!(before.fields_added_by(&retyped), None);
    }

    /// Anything else stays a conflict: a new field that is required, a changed saved field (nested
    /// included), a changed `required` or `additionalProperties`, a changed character schema,
    /// calculations or validation, another schema id, or a declaration without a state schema.
    #[test]
    fn other_character_contract_changes_are_not_reviewed() {
        let before = character(state(saved(), &["hp"]));
        let added = json!({"type": "array"});
        let refused = |after: ParticipantArtifactDeclaration, why: &str| {
            assert_eq!(before.fields_added_by(&after), None, "{why}");
        };
        refused(character(state(with("motto", added.clone()), &["hp", "motto"])), "required");
        let mut retyped = with("motto", added.clone());
        retyped["hp"] = json!({"type": "number"});
        refused(character(state(retyped, &["hp"])), "a saved field's type changed");
        let mut nested = with("motto", added.clone());
        nested["conditions"]["items"] = json!({"type": "integer"});
        refused(character(state(nested, &["hp"])), "a saved field's nested shape changed");
        refused(character(state(with("motto", added.clone()), &[])), "required changed");
        let mut open = state(with("motto", added.clone()), &["hp"]);
        open["additionalProperties"] = json!(true);
        refused(character(open), "additionalProperties changed");
        let mut titled = state(with("motto", added.clone()), &["hp"]);
        titled["title"] = json!("State");
        refused(character(titled), "another schema key changed");
        let widened = character(state(with("motto", added.clone()), &["hp"]));
        let mut schema = widened.clone();
        schema.schema.insert("required".into(), json!(["name"]));
        refused(schema, "the character schema changed");
        let mut calculations = widened.clone();
        calculations.initial_state_calculations.clear();
        refused(calculations, "the calculations changed");
        let mut validation = widened.clone();
        validation.initial_state_validation = json!({"rules": []}).as_object().cloned();
        refused(validation, "the validation changed");
        let mut renamed = widened.clone();
        renamed.schema_id = "test.other".into();
        refused(renamed, "the schema id changed");
        let mut bare = before.clone();
        bare.entity_state_schema = None;
        assert_eq!(bare.fields_added_by(&widened), None, "no saved state schema");
        let mut listed = state(with("motto", added), &["hp"]);
        listed["required"] = json!(["hp", "motto"]);
        let mut early = state(saved(), &["hp"]);
        early["required"] = json!(["hp", "motto"]);
        let before = character(early);
        assert_eq!(before.fields_added_by(&character(listed)), None, "already listed as required");
    }
}
