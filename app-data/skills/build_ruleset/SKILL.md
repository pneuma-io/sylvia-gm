---
name: BUILD RULESET
description: Create or revise an installable Sylvia GM Ruleset from the user's game rules, validate the package, and report actual behavior-test coverage.
---

# BUILD RULESET

Use this workflow when the user wants to create, convert, or revise the mechanical Ruleset at the
base of a Sylvia campaign. Begin from their natural request. Do not require a form or ask them to
choose a workflow they have already entered.

A Ruleset package is the executable mechanical contract beneath Campaign Setting and Campaign
Plan. It declares state, legal actions, deterministic procedures, participant artifacts, content,
and presentation surfaces. It is not a prose summary of the game. The user's existing rules source
remains canonical when they have one; package files are an implementation of that source, not a
second design authority.

## 1. Establish authority before translating

Identify the sources the user supplied or explicitly authorized. Record their exact identities,
versions or revisions, and stated reading order. Follow repository instructions and source-local
authority rules. Prefer canonical atomic sources over summaries, navigation files, examples, or
prior model knowledge.

Ask only when a missing answer would materially change play or the package boundary. Do not ask a
fixed questionnaire. Do not silently resolve contradictions, invent an absent mechanic, replace an
explicitly unresolved choice, or redesign a rule merely because the runtime cannot yet express it.
Permitted research may locate public technical documentation; it may not substitute a convenient
third-party rules account for the user's stated authority.

## 2. Build a mechanic-family and support inventory

Inventory only what is needed to implement and demonstrate the Ruleset. Group ordinary content under
reusable mechanic families instead of turning each spell, item, move, or ability into a bespoke
operation. For every family, track its source locator, required state, genuine choices, GM judgments,
procedure, outputs, timing, persistence, UI needs, and representative conformance case. Cover, when
present:

- actors, groups, ownership, decision scopes, and turn or phase structure;
- attributes, resources, conditions, inventories, relationships, and other persistent state;
- checks, randomizers, tables, modifiers, branching, and success or failure procedures;
- actions, reactions, interrupts, costs, targets, prerequisites, and effect ordering;
- maps, positions, zones, visibility, paths, or other spatial requirements;
- content records and references supplied by Campaign Settings or campaign state;
- participant-owned artifacts and their schemas;
- player-visible surfaces, dynamic action intents, private projections, and GM-only information;
- save, reopen, replay, migration, and provenance requirements.

For every applicable content row, keep Reference Availability (`included` or `excluded`) separate
from Gameplay Resolution (`not_applicable`, `engine_family`, `engine_specialized`, `hybrid`,
`gm_adjudicated`, or `unsupported`). `gm_adjudicated` is an honest playable result, not a euphemism
for unfinished work. Do not put `pending`, test identities, or development milestones into installed
support claims. Keep the inventory compact and source-linked; do not copy the entire source corpus
into it.

## 3. Map rules to neutral Sylvia primitives

Compose the package from existing declarative primitives: namespaced state, bounded reads and
writes, arithmetic, deterministic dice and tables, closed branches, procedures, resources,
conditions, timing, participant artifacts, content declarations, package tools, and UI surfaces.
Use a shared engine primitive only for the neutral fact it owns; the package still owns the rule's
meaning and consequences. Keep public parameters and state shapes closed enough to reject malformed
calls. Preserve stable IDs and explicit ordering wherever replay could otherwise differ.

Do not turn a familiar game's vocabulary or data shape into a universal engine assumption. Do not
embed executable plugins, arbitrary code, network access, or filesystem authority in package data.
Do not encode a model-supplied answer as deterministic truth when owner-authoritative state or an
engine query must decide it.

When an honest mapping is impossible, stop only that mechanic slice and report the smallest missing
generic capability with its required inputs, physical or logical facts, deterministic result,
validation bounds, and replay needs. Ask whether the user wants to defer that slice, use explicit GM
judgment, change the design, or schedule core work. Never approximate it silently and never publish
the package as complete while calling the slice implemented. Report this outcome with the stable
status code `missing_engine_capability`.

Before reporting a missing capability, inspect the current package schemas and built-in adapters.
In particular, Sylvia provides neutral coordinate maps and deterministic spatial queries, a
package-driven `tactical_grid` surface, package-owned actor or side decision scopes, and a
privacy-filtered `network_graph` surface. A durable network topology belongs in package state;
discovery changes its visible projection rather than creating nodes. Bind a visible graph node to a
visible tactical entity with the renderer's physical-identity reference. The host supplies display,
selection, cross-surface navigation, validation, and the ordinary owner commit path; the Ruleset
supplies every game-specific movement, firearm, intrusion, privilege, detection, and remote-function
rule.

## 4. Author readable compact source

Use this ordinary workspace layout:

```text
ruleset-draft/
  ruleset-source.yaml
```

Author identity, participant shapes, game-specific definitions, mechanic families, public actions,
private mechanics, genuine decisions, honest support claims, and an optional compact operating guide.
For new character creation, each participant declaration needs both `entity_state_schema` and
`initial_state_calculations`. Define the complete starting data, then distinguish authored choices
from calculated outputs. Calculations use ordered `set` records with a declared field and
an expression, plus an optional condition; expressions read only `participant`, `state`, and
`setting_data` (world-specific character choices declared by the current Setting). Mechanical
effects of those choices stay in the contained Ruleset's formulas.
Results must match the target's declared JSON type. Parent and child targets cannot overlap.
An empty calculation array is valid when the Ruleset deliberately makes every starting field
authored. Where a maker writes a value the rules know, such as a new character's most health, list it
under `replaces` in `initial_state_validation`: a `set` of that authored field, an optional
`condition`, and `from`, a text expression for what the value is made of. The Ruleset's value takes
the place of one that differs when a character is made, and saved characters keep theirs. Missing required inputs are errors, never defaults. A Setting owns its characters and
uses this declaration from its contained Ruleset. Retrieve `get_content_definition` with name
`ruleset_source` for the compact authoring container. Before authoring executable effects,
expressions, procedures or calls, retrieve `get_content_definition` with `name: package_runtime`
and inspect `definition.procedural_definition.executable` for the accepted runtime language and
its validation owners. Use `section: /procedural_definition/executable` for a focused reread.
Load these definitions on demand, and use `check_ruleset_draft` and normal package/runtime
admission to validate the result. Reading a reference alone does not establish validity or play.
For each parameter, declare whether its authority is `choice`, `gm_judgment`, or `state`. Use
`from_state` for state-owned facts so they are resolved from fresh authority and omitted from the
model interface. Put spatial queries inside family effects; Builder derives the corresponding engine
feature requirement. Do not ask the user to supply package hashes, runtime contracts, archive fields,
manifest tool declarations, content roots, or generated content declarations.
What a creature does by itself must never stop its turn: ask the rule first in a `dry_run` step,
whose `do` steps may only look and save nothing, then act, or take its `on_refusal` steps instead.

For game panels, add optional `ui_surfaces` entries with `id`, `capability`, `renderer`, and `source`.
The compiler supplies a title from the ID, a neutral icon, source order, 180px default height, 96px
minimum height, no group or actions, and docked placement with both docked and window placement
allowed. Override those fields when the Ruleset needs different presentation. Existing renderer
and source schemas still apply; declaring a panel does not create its data.

A control's `choices` list what the player can pick for an input: `from` gives the values, `label` the
words for each, and `where` which of them belong in the list. Leave out with `where` only what never
belongs there; what can't be used now stays in the list and is refused with a `reason` in the
action's `pre_conditions`.

An optional `panel_layout` selects the Ruleset's starting arrangement. Use exactly `version: 1`,
`sidebar`, `windows`, and `hidden`. A tree is either a tab group (`kind: tabs`, unique `id`, `panels`,
`active`) or a split (`kind: split`, unique `id`, `axis: row` or `column`, `ratio` from 0.1 to 0.9,
`first`, `second`). The sidebar may be null. Each window has a unique `id`, `title`, and nonempty
`tree`; `hidden` is a list of panel IDs. Reference only this Ruleset's declared panels, place each
at most once, and respect its allowed placements. Omitted panels appear in the sidebar. Players
can change and save the arrangement. Compilation emits the layout artifact and host requirement;
do not write generated files or package UI code.

The compact source is the normal human- and agent-maintained artifact. Sylvia deterministically
compiles it into runtime YAML, a manifest-owned public tool surface, compatibility declarations,
support declarations, hashes, and archive layout. Do not edit generated runtime or archive bytes.

When you revise a Ruleset that has already been installed, keep its saved campaigns able to update.
A campaign stays on its version until the player takes the new one, and an update is refused when it
drops or changes something a saved campaign can hold or name. Unless the user agrees that saved
campaigns stay behind, give the source a new `version` and follow these rules:

- These may change freely: what an action does (its effects, costs, `pre_conditions`, results and
  narrative), descriptions, the values in `definitions`, and the `operating_guide`. You may add
  actions, definitions, procedures and panels.
- Keep every public action with its `capability`, `writers` and `turn_statuses`, every definition and
  its fields, every procedure and resource, and every panel with its controls in their order. When a
  better control does an old one's work, add it to the same panel with `replaces: <the old one's id>`
  and its own `granted_when`, and leave the old one as it is: the player is shown one of the two.
- Keep `participant_artifacts` as they are, with two exceptions: a character's state may gain optional
  fields, and `initial_state_validation` may change in any way, because it checks characters being made
  and never those already in a campaign. The new version's actions must still work for a saved
  character the new check would refuse, such as one without a choice it now asks for.
- Keep every required input; an action's own optional one may go. Add an input only as optional.
  Add a field inside an input only as optional, and only to an object that sets
  `additionalProperties: false`. Never remove a field inside an input.
- Never make an optional input or field required, and never change a type or a limit. An input or
  field may stop being required.
- A text may gain choices but never lose one. To retire a choice, keep it in its list, leave it out of
  the control's `choices`, and refuse it with a `reason` in the action's `pre_conditions`.
- To retire an action, keep its name and inputs, drop its `pre_conditions`, and make its first effect a
  `require` with `condition: 'false'` whose `error` names the action to use instead. The Game Master
  isn't offered it.
- A source record in the content declarations may be added, and may carry a new `version` and hash. One
  that goes, or whose id, `document_id`, `media_type` or `license_id` changes, stops the update.

When a new version changes something the player will notice, add an entry for it at the top of
`player_changes` (`version` and `lines`): one to five plain lines, each saying what the player can now
do or will see, in the game's own words. Sylvia shows them before the player takes the update. Leave
out internal names, file names and anything the player won't meet. Keep the earlier entries, since a
campaign may skip a version: when you revise from an installed package, carry them forward from its
`ui/player-changes.json`. If nothing changes for the player, add no entry.

When characters gain levels, declare `character_building.advancement`: its choices, the internal tool
that applies them and the public `action` that takes a level. The player's level card is drawn from it.
When the action asks the player first, have the question list every choice from its `named` input.
List the actions that award a level in `awarded_by`. Give an option `needs` when it can only be picked
with another, and `aside` for a few characters at its edge. Give a choice a `default` only where one
answer is usual and loses nothing, never where the character keeps the pick. Give lasting picks a
`recommended` list instead, best first: a companion's card shows those picks and takes them in one press.
Options you would only fall back on go in `last_resort`. When a new version asks for a pick that
characters past that level never made, offer it in `character_building.between_levels`, with an action
of its own. On a precondition of a control that needs the pick, `opens: between_levels` lets a press open
that card.

When a character that came with one of the Ruleset's Campaign Plans started with a wrong value, correct
its file for new campaigns, and add `corrections` to this version's entry for the ones already being
played: the `characters`, each as `plan-id/character-id`, a plain `reason`, and every place the value
is kept, each with what it `was` and is `now`, or `keep: true` with the `while` in which an effect sets
it. For a count the character should have had more of, give the number to `add` instead. A character in any
other state is left alone. Never correct a character the player made. Carry earlier corrections forward
from `ui/character-corrections.json`: a version without them can't be taken as an update.

When this version keeps something about a character in another place than the one before it, name an internal
tool as `after_update` in the runtime's `character_building`. An update runs it once on every saved
character. It must change nothing the second time.

For a deliberately small Ruleset or advanced low-level control, the guarded direct-runtime layout
(`package.json` plus `files/runtime/ruleset.yaml`) remains available. Treat it as the explicit
advanced path, not the entry requirement for ordinary creation.

## 5. Author, run and correct saved behavior tests

Call `check_ruleset_draft` to check the current source, package, references and runtime before
publication. It uses installation's validators and preserves the unfinished draft without saving
a candidate or changing a campaign. When validation returns structured diagnostics, use its stable code, file, and YAML/JSON
path to correct the compact source and retry. Ask the user only when the failure exposes a genuine
missing rule or design choice; do not ask them to translate generated package fields.

Retrieve the `ruleset_tests` content definition before writing tests. Save scenarios in the compact
source's `tests` field. For the advanced descriptor format, use `files/tests/scenarios.json` and
include that path in content declarations. Author initial state, scripted GM tool/narration replies,
individual die faces, and expected outcomes. Scenarios use the real campaign loop in disposable
storage; they do not call an external model or evaluate prose quality. Scripted replies call tools
directly, so scenarios run without the tool loader that live play may use: each request lists every
tool offered so far and says which can be called. Use request expectations to check when narration
is withheld or control returns to the player.
After a direct `player_action` step, use `player_action_response` to test the normal GM response
to its saved result. That step takes replies and expectations, without a player message.

Call `test_ruleset_draft` during ordinary authoring and after relevant edits. Check meaningful
outcomes for public actions, important rejected inputs and preconditions, and sequences where
actions affect each other. A `covers` label alone proves nothing. Assert actual state or result
values, not only that an action committed. Use `tool_results` to assert rejected operations.
Controlled dice are individual faces in consumption order, not a random seed. Unexpected requests
or unused replies/dice fail the scenario.

Read the returned status, coverage gaps and failing step's expected/actual values. Correct the
Ruleset when it differs from the agreed rule. Change an expectation only when the rule establishes
that the expectation was wrong; explain the correction. Never change expectations merely to pass.
Keep unfinished drafts and report missing tests, cancellation or execution errors as unfinished.
Existing content without saved tests remains usable, but new/revised Builder candidates need tests.

When the draft is usable, call `publish_ruleset_candidate`. Sylvia deterministically materializes
and pre-admits the archive, runs package/runtime validation and saved tests against that exact
candidate, checks coverage, then records a non-active
candidate, and writes the installable artifact at:

```text
ruleset-draft/output/candidate-<closure-sha256>.sylvia-gm-package
```

Never edit that generated archive by hand. Repeating publication for unchanged inputs must return
the same closure and artifact bytes. Publication does not activate the candidate, replace a live
campaign Ruleset, or prove a mechanic that remained blocked.

## 6. Report results and hand off installed playtesting

Report:

- candidate identity, package identity/version, closure hash, and relative artifact path;
- authoritative source identities and provenance used;
- package validation results, behavior cases actually run, and cases still not run; include dice,
  results, and repeat-action evidence only when they were produced by the testing tool;
- Reference Availability and Gameplay Resolution counts, including every `unsupported` row;
- each missing engine capability or unresolved design choice without invented behavior;
- the explicit next action required to select the candidate during campaign setup or other
  authorized activation flow.

Give the player or a separate tester a short installed smoke-test handoff (a representative campaign
journey): select the candidate explicitly, create the test participant, run representative actions,
save, close, reopen, and repeat an action with the same identity to check that its effects are not
applied twice. Ask the tester to check saved state, selected package, chronology, and visible results.
Builder does not operate that installed campaign or activate the candidate. Report installed play
as unverified until the tester provides evidence, and attribute that evidence to the tester. Missing
agent-accessible execution support remains a testing gap; do not claim the Ruleset is fully tested
because publication succeeded.
