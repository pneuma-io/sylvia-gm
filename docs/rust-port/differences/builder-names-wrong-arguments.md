# A Builder tool called with wrong arguments says which ones

- Part: Builder
- Why: the refusal was the tool's code alone, so the model had to guess what was wrong. Claude Code and Codex name the field.
- Test: `source_tool_vectors`, `character_tool_vectors`, `plan_tool_vectors` and `ruleset_tool_vectors` (the entries of `tests/vectors/intended_628.json` that name this file), `the_argument_check_reads_every_builder_schema`

When the model calls a Builder source, library, Plan, Ruleset or character tool with a missing,
unexpected or wrongly typed argument, the refusal keeps the tool's code and names each field to fix
("The required parameter `ruleset_id` is missing"). The tool does nothing else first; each used to
check what it read in its own order, often after reading the owner's state.

- Every refusal has one shape: `success: false`, the tool's `code` and `error`. The participant-file,
  Plan and Ruleset tools no longer add `status: "rejected"`, the participant-file tools
  `state_changed: false`, or the Ruleset tools "<tool> takes no arguments."
- A wrongly typed `query` or an unknown `action` of `inspect_library_sources`, and a wrongly typed
  `section` of `get_content_definition`, get the tool's usual code instead of a narrower one.
- An optional argument sent as `null` counts as left out. `inspect_library_sources` refused it.

The workspace file tools, `ask_question` and the research tools still check their own arguments. The
code is `sylvia-agent`'s `tool_args`; `docs/architecture/tool-arguments.md` says how a tool joins.
