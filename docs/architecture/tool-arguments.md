# Tool arguments and replies

How a GM or Builder tool reads the arguments a model sends and builds the reply the model reads. Every new tool follows this from its first pull request; existing tools move to it under #916.

## Arguments

Parse the call's arguments once, where they enter, into a struct for that tool. The handler then reads fields, never the map.

```rust
/// `select_builder_setting`'s arguments: `candidate_id` is required, and may be `null`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectSetting {
    #[serde(deserialize_with = "tool_args::nullable")]
    candidate_id: Option<NonBlank>,
    setting_id: NonBlank,
}

let Ok(SelectSetting { candidate_id, setting_id }) = tool_args::parse(params) else {
    return Ok(Reply::code("builder_source_parameters_invalid").into());
};
```

- `tool_args::parse` (`crates/sylvia-agent/src/tool_args.rs`) turns the arguments map into the struct.
- Put a check that several tools share into a type, so a parsed value never needs checking again. `NonEmpty` and `NonBlank` are the text checks so far. Add a type there when a second tool needs the same check.
- Serde's defaults mean:
  - an unknown field is ignored unless the struct has `#[serde(deny_unknown_fields)]`;
  - a missing `Option` field reads as `None`. Use `deserialize_with = "tool_args::nullable"` for a field that must be present but may be `null`, and `#[serde(default)]` for a field that may be left out;
  - integers are only JSON integers: `5.0`, `true` and `"5"` are refused for an `i64`.
- A refusal keeps the tool's own error code. A tool that refuses every malformed call with one code needs only the `Err` arm.
- The schema the model is shown stays data (the tool's JSON definition), so the request keeps its bytes. The struct must accept what that schema allows. A tool's vectors or tests show that it does.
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
