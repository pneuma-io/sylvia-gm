# Tool arguments and replies

How a GM or Builder tool reads the arguments a model sends and builds the reply the model reads. Every new tool follows this from its first pull request; existing tools move to it under #916.

## Arguments

A tool's arguments are checked against the schema the model was shown, then parsed once, where they enter, into a struct for that tool. The handler reads fields, never the map.

```rust
/// `select_builder_setting`'s arguments: `candidate_id` is required, and may be `null`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectSetting {
    #[serde(deserialize_with = "tool_args::nullable")]
    candidate_id: Option<NonBlank>,
    setting_id: NonBlank,
}

ToolSpec::typed(definition, toolsets, "builder_source_parameters_invalid", move |SelectSetting { candidate_id, setting_id }| {
    selection.select_setting(candidate_id.as_ref().map(|id| id.0.as_str()), &setting_id.0)
})
```

- `ToolSpec::typed` checks the schema, parses with `tool_args::parse` (`crates/sylvia-agent/src/tool_args.rs`) and refuses either failure. A tool not yet typed opts into the schema check with `.refusing_arguments_as(code)`.
- A refusal keeps the tool's own code and names every wrong field in Claude Code's words, all at once and sorted by field: `{"success": false, "code": "<the tool's code>", "error": "select_builder_setting failed due to the following issue:\nThe required parameter `candidate_id` is missing"}`. Serde's own text never reaches the model.
- An optional argument given as `null` counts as left out; models send it for an argument they don't use. The check removes it before the tool runs, so every checked tool, typed or not, sees the arguments without it. A required argument that may be `null` keeps its `null`.
- A tool joins the check only when its schema says what it really takes. Some don't yet: `ask_question`'s schema lists neither the option objects nor the `plan_complete` type its prompt asks for.
- The checker (`sylvia_domain::schema_admission`) leaves `default`, `pattern` and an `anyOf` other than the nullable form to the tool's struct, at any depth. It leaves alone a schema it can't read, such as a Ruleset's participant schema. Whether it can read one is decided by reading the whole schema, nested parts included, before the arguments are checked, never by which arguments happen to arrive. `the_argument_check_reads_every_builder_schema` reads each fixed one.
- The struct and the schema must agree. Give each typed tool a line in a test calling `tool_args::assert_agrees::<T>(definition)`: whatever the schema refuses, the struct refuses too, so a caller without the schema check is no looser; whatever the schema passes, the struct takes or refuses with a rule that names the field ("must not be blank").
- Put a check that several tools share into a type, so a parsed value never needs checking again. `NonEmpty` and `NonBlank` are the text checks so far. Add a type there when a second tool needs the same check.
- Serde's defaults mean:
  - an unknown field is ignored unless the struct has `#[serde(deny_unknown_fields)]`;
  - a missing `Option` field reads as `None`. Use `deserialize_with = "tool_args::nullable"` for a field that must be present but may be `null`, and `#[serde(default)]` for a field that may be left out;
  - integers are only JSON integers: `5.0`, `true` and `"5"` are refused for an `i64`.
- The schema the model is shown stays data (the tool's JSON definition), so the request keeps its bytes.
- Pass the parsed values on as types (`&str`, `i64`, `Option<&[String]>`), not as a rebuilt map, through the owner port and into `sylvia-app`.

## Replies

A reply with fixed fields is a `#[derive(Serialize)]` struct. Its fields appear in declaration order, which is the order a Builder reply has always had.

```rust
#[derive(Serialize)]
struct ReferenceMatches<'a> {
    path: &'a str,
    matches: Vec<ReferenceMatch>,
    next_offset: Option<usize>, // null when there are no more
}

return Ok(Json::from(Reply::done_with(&ReferenceMatches { path, matches, next_offset })));
```

- Builder: `Reply::done_with(&reply)` (`crates/sylvia-agent/src/tool_reply.rs`) puts `success` first, then the struct's fields. `Reply::code`, `Reply::coded` and `Reply::refused` are for refusals.
- GM: `tool_args::fields(&reply)` gives the struct's fields as the result map the turn records. GM tool results are sent with sorted keys, so field order doesn't matter there.
- Encode with `sylvia_base::json`, as everywhere (`docs/rust-port/README.md`, rule 3).

## What enforces it

`cargo xtask ratchet` counts untyped JSON maps (`JsonMap`, `Json::Object`, `serde_json::Map`) per crate, and the count may only fall.
