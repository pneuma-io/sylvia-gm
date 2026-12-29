# Builder content formats

The installed catalog is owned by `domain/content_definitions.py`. Call
`get_content_definition` without a name to list it, then request the applicable
name. Each definition returns its versioned schema, file role, valid example,
invalid example with a correction, and procedural admission requirements.
`section` accepts a JSON Pointer such as `/schema/properties`, `/example`, or
`/requirements`. A section response includes the complete definition's hash.
Read the relevant section instead of truncating a large definition.

## Current inventory

Coordinate-map occupied space can be declared independently of physical body clearance. A
`coordinate_map` source may supply `occupied_space` with an `actors` state source and a
`declaration` literal object containing `convention`, `category_field` and `widths`. The
category is an explicit integer index into positive diameters in map units. Actor binding
uses the surface's declared `actor_reference`; the projection exposes only the resolved
diameter and convention, never the underlying actor records. Missing or invalid categories
produce an unavailable-space diagnostic. They do not acquire a default diameter.

SRD Lite selects `srd.5.2.1.control-circle.v1`: Tiny, Small, Medium, Large, Huge and
Gargantuan use diameters 2.5, 5, 5, 10, 15 and 20 feet, from saved `size_rank` 0 through 5.
This is the owner-selected gridless adaptation of the square combat spaces in
[SRD 5.2.1, page 14](https://media.dndbeyond.com/compendium-images/srd/5.2/SRD_CC_v5.2.1.pdf#page=14).
It does not describe physical body width or claim that circles equal tabletop squares.
The centre is authoritative XY; elevation remains the saved base Z with a separate height label.
Physical boxes, radii, facing and heights remain unchanged for walls and spell geometry.
In an SRD Lite fight, the distance between two creatures runs from the edge of one circle to the edge of
the other's, and an area treats a creature's round body as a square of the same width.

The neutral `circle_overlap` query accepts two active scene identities, their explicit
positive radii and a destination. It returns the open overlap interval, source occupancy
and endpoint occupancy, with ordinary spatial provenance. Horizontal tangency and vertical
body-face contact are clear. Vertical relevance uses the existing physical base Z and body
height. It uses the shared engine's 1e-12 numerical tolerance, not a sampled physics loop.
Packages require `spatial_circle_overlap.v1` to consume it.
A `body_proximity` query takes the same two radii, `moving_radius` and `fixed_radius`, each on its own
optional. With them the distance runs from the edge of one creature's circle to the edge of the other's,
0 when they touch, and counts a height gap as part of the straight line. A radius left out, or null, means
the drawn body, for a thing that controls no more than it fills.
An `area` query takes up to 256 optional `circles`, each with an `entity_id` and a `radius`: those creatures are
in the area when any part of their circle is, touching included, and everything else counts as it is drawn. With
a `destination`, and a `start` when the move doesn't begin where the creature stands, its result adds `entry`
and `exit`, the parts of the move from 0 to 1 at which it first and last touches the area. A move is followed
through boxes, cylinders and spheres, and may leave the map: a moving area's creatures are told against it. An
area may reach past the map's edge. In place of `shape` a query may give `shapes`, up to 64; being in any of them
counts.
An optional `origin` prices or checks a later segment without relocating the mover.
The neutral `crossed_terrain` query takes a `start` and an `end` and returns that line as `pieces`, in
order, cut where the ground's cost changes: `entry` and `exit` as shares of the line, and the `cost` of
the scene's `terrain` cell there, or 1 where there is none. A cell counts on its own layer only. Its
edge belongs to it, and where two cells with a cost share the line the dearer counts. SRD Lite takes a
cost above 1 as what a foot of moving on that ground costs; 2 is Difficult Terrain.
Within an action, an identical explicit-origin overlap can reuse its first proof when
the fixed position and both body heights are unchanged. Current body admission runs
before reuse, and the result retains the original snapshot identity. Default-origin
queries and explicitly selected snapshots keep their exact snapshot identity. The
128-record evidence cap and shared operation budget remain in force (a `circle_route` found
brings more for its own legs, below).
Equivalent finite numeric encodings, including signed zero, share overlap proof keys
after admission. Admitted inputs, recorded queries and returned provenance remain intact.

A `placement` query takes an optional `lattice`, which limits it to points a fixed step apart:
`{step, offset, width, reach, taken}`. Places are `offset` plus whole steps, no farther than
`reach` from `origin` on each axis. `width` is the side of the square space about a place that must
be on the map and overlap no taken space, and `taken` lists up to 64 bodies, each
`{entity_id, width}`, with the space each fills about where it stands, as high as that body. The nearest free place wins; equally near ones go by how near they
are to an optional `toward` point, then by the higher first and second coordinate. The
other blocking objects are tested against the body's own outline, not the whole space, so a wall may
stand in part of the space. The way straight from `origin` to a place must cross none of them either.
It is a line without width, so it may pass a gap the body wouldn't, but not a corner where two objects
touch, nor a way that touches an object on each side; bodies in `taken` don't block it. A point exactly on such a corner is on both sides of it:
with `toward`, the side of that point is meant, and without it a place on either side may be chosen.
With an optional `surface` metadata selector, when the point lies on the top of such a geometry the
middle of its place does too; a wide body may still stand partly over an edge. The
result adds `blocked_by`: `null` when a place was found and only then, else what keeps the body from
the nearest one (`bounds`, `geometry`, `entity` or `surface`), `origin` when the point itself is
inside a blocking object (off the map it is `bounds`), `reach` when no place is that near, or `places` with
`candidate_limit`, when there are more than `max_candidates`. It names nothing. A lattice takes no `containing_zone_id` and no `reference_face`. Three more optional parts: `from_inside`, `true` when a point
inside a blocking object is no reason to stop: what the point is inside doesn't block the way out,
everything else still does, and the place itself is clear of all of them; `height`,
when what is placed is higher than the body itself (a mount with its rider), and
`without_geometry`, up to 64 geometries to leave out as if they weren't there, as
`exclude_entity_ids` does for bodies. An id the map doesn't hold is accepted, since a player's map
leaves hidden geometry out: a preview and the action it shows can then choose the same
place without telling what only the action knows.

`spatial_circle_route.v1` adds the neutral `circle_route` query. Packages supply the
moving entity and radius, destination, metadata selector, and up to 64 active entity
circles with explicit radii and passage-blocking flags. The engine selects a deterministic
polyline around blocking circles using circumscribed polygons. Their base 16
support lines gain facing tangents for disjoint circle pairs, preserving narrow passages
between their declared circles. Lazy A* tests candidate edges in Euclidean lower-bound
order rather than checking every outgoing edge before advancing. Every selected leg checks
continuous circle overlap, physical footprint clearance and map bounds. Intermediate
endpoints also avoid passable creatures: a corner inside one moves straight out from the
creature it goes round until it is clear. A goal where the body cannot stand is no way at
once, without a search. A body that already overlaps something solid where
it stands may leave it: that solid doesn't block a leg on which the overlap grows at no point, and one
whose middle is inside comes out on the nearest side only. A `sweep` answers the same, and stays blocked
for a move of no length, so it still tells whether a body fits where it is. Search is bounded to 16 blocking circles and
16,384 edge tests; exhaustion is reported, and no continuous-space shortest-path claim is made.
`spatial_route_pricing.v1` names what a package needs to price such a route and walk it: `thorough`
and `along_route`, described here. A package that uses either requires it, so a Sylvia without them
names it when it refuses to import the package.
With `thorough: true` a search that runs out is tried once more, with as many tests again and
tangents only for pairs so close that the 16 lines alone would close their gap; `tests` is then
the second try's. It also answers at once when the blocking circles alone part the goal from the
mover. Every other answer is the same with and without it.
A route found brings its action more to work with. Each leg, for up to 48 legs, brings 8 evidence
records and 3,000 operations, and 260 operations more for each zone on the map; all legs together
bring at most 48 x 3,000 = 144,000. The operations can only be spent in a `for_each` over that
route's `points` that says `along_route: true`: put it on the loops that price the route or walk it, and
on no other. Any other loop over the points, for a preview or a warning, spends the action's own 20,000
and counts for nothing here. Until something on the map has moved, the `along_route` loops may take at
most three sevenths of what 1,800 operations a leg leave of the 144,000 (30,085 for 41 legs): a route
priced within that can be walked with the rest, so a check answers as the move does. A way of 80 legs or
more is allowed nothing for pricing and is refused. A straight way with nothing in it is a route of one
leg. So one action runs at most 20,000 + 144,000 = 164,000
operations and stores at most 128 + 48 x 8 = 512 records, and one that never asked for a route
20,000 and 128 as ever. An action that asked for a route and goes past either limit is refused
with "The rules can't find a way there. Choose a nearer spot.", and when it was carried out Full
Audit keeps a `ran_out_on_the_way` record: which limit, what was used, and whether that was before the
move, on the way or after it. A Ruleset can't set any of these. The numbers were measured on SRD Lite's move rules, and nothing else in them is SRD
Lite's: a Ruleset whose legs cost more gets that refusal sooner.
For elevation changes, polygon supports use both endpoint elevations and include blockers
whose body heights overlap the intervening elevation range. Every sloped leg uses the
same continuous three-dimensional clearance checks and Euclidean distance as direct moves.
No intermediate elevations are generated; the existing search bounds still apply.
Optional `edge_costs` supplies up to 16,384 directed `{start, end, cost}` records, each
priced at least at its geometric distance. Unknown edges retain Euclidean lower bounds;
the engine interprets only numeric prices. Returned `distance` remains physical length.
SRD admits the requested endpoint separately and prices candidate legs through its existing
Difficult Terrain union and movement modifiers. If a candidate is unaffordable, it feeds those
prices back into the graph and tries again, for at most eight candidates sharing the original
16,384 edge-test allowance and the existing action-operation budget. Exhaustion refuses
without spending; this bounded search does not guarantee terrain-optimal continuous routing.
Detour preparation retains native eligibility and movement-mode budget refresh without
requiring the initial geometric leg to be affordable. The selected route's total still
passes the original affordability guard and clamp before any leg is committed.
It checks the full selected budget and executes each leg through the existing
movement and Reaction owners. A saved Reaction retains the final destination for replanning.
Only a forbidden direct creature crossing selects detour search. Other moves retain the
original clearance, cost and special-form qualifiers.
The preview draws the selected visible-scene route and quotes its qualified movement cost.
Its first and last points retain the actor position and requested destination, including
elevation. Full-scene execution can take a different route without exposing hidden creatures
in advance.

The grid `path` query leads to a `goal` cell. For a creature that must run from something, give
`away_from` and `max_cost` in its place, and the path leads as far from that point as so much
movement, in cells, allows. A creature with nowhere farther to go gets its own cell back. The
ruleset then walks it there with its own movement rules:

```yaml
- spatial_query:
    scene: state.scene
    operation: path
    query:
      map_id: '{_scene.map.id}'
      start: '{_runner_cell}'
      away_from: '{_feared_point}'
      max_cost: '{_cells_of_movement}'
      never_nearer: true
      moving_radius: '{_runner_radius}'
      circles: '{_other_creatures}'
      exclude_entity_ids: '{_creature_ids}'
      allow_diagonal: true
      corner_policy: forbid_cutting
      include_entities: true
      moving_entity_id: '{_runner_id}'
      max_steps: 10000
  store_as: _way
```

`never_nearer`, the spaces and `exclude_entity_ids` are optional. With `never_nearer` no step comes
closer to the point, even to get farther later. `moving_radius` and `circles` are the creatures'
spaces of a `circle_route` query: the runner passes through a creature that is not `blocking`, but
never stops inside one. `exclude_entity_ids` lists the bodies that don't fill their cells, so that a
creature counts by its space alone. The cells of the answer are the places it may stop, in order.
Its position in each is where it stands now, moved by whole cells. A package that asks with
`away_from` names `spatial_path_away.v1` in `compatibility.requires`; a Builder draft does so by itself.

A `dry_run` step asks whether the rules allow something and saves nothing, whatever the answer. It is a
look partway through an action. When the answer is no, the rule does something else, so what a creature
does by itself can't stop its turn:

```yaml
- dry_run:
    do:
    - call: check_the_way
      params: {creature_id: '{_runner_id}', destination: '{_place}'}
    - set: {field: _clear, value: true}
    on_refusal:
    - set: {field: _clear, value: false}
- call: move_creature
  params: {creature_id: '{_runner_id}', destination: '{_place}'}
  condition: _clear == true
```

The `do` steps, and those of every tool they call, may use only what a check before an action may
use: `set`, `require`, `call`, `condition`, `for_each`, `sort`, `list_push`, `list_pop`,
`table_lookup`, `spatial_query`, `moment`, `feature`, `period` and another `dry_run`. Rolls, damage, questions, clocks and moves
come after the dry run. The ruleset check reports any other step written in `do`, and a call to a
tool that always runs one; a tool that runs one only sometimes fails the action when it does.

Nothing saved that the `do` steps change stays changed: when they are done, every creature, count and
place is as it was, and the rule reads it so. The rule's own names they set, such as `_clear`, stay, and
that is how the dry run hands on what it found. When a `require` or an opening condition refuses, those
names go back too and the steps of `on_refusal` run. `on_refusal` is optional. A package with the step
names `dry_run.v1` in `compatibility.requires`; a Builder draft does so by itself.

Hand on answers, not ids. A row the steps added to a saved list is gone after them, and so is the count
its id was made from, so the next row may get the same id. A creature can't be added there at all.

A mistake in the ruleset, a wrong input among them, fails the action as anywhere else, and so does a
rule whose one condition refuses while another couldn't be worked out. A called rule's cost is neither
checked nor paid, as in any call, and a rule that begins a turn or ends a fight can't be called there.
The steps and their map questions count towards the action's limits all the same, and an action that
goes past one fails: an action keeps the answers of 128 map questions. So try a fixed, small number of
times.

A runtime file may hold 32 MiB and 1,200,000 structural nodes, counted once its parameter
declarations are filled in, with a depth of 64 and 25,000 members in one object. A larger one is
refused when the package is installed. All the files of a ruleset the Builder makes may hold
64 MiB together.

`player_controls.preflight` may name up to four deterministic private tools, in order,
under `player_action_preflight.v1`. They receive the action's matching parameters and
run on disposable owner memory with the existing shared operation/depth budget. Context
and derived state projections may refresh there; dice, spatial mutation, participant
mutation, publication and choice effects are rejected before execution. No preflight
mutations reach campaign persistence. Availability and preview cards use player-known
spatial facts and selected scalar results. SRD reuses its actual
endpoint and route/budget qualifiers, then requires confirmation before commitment.
`player_controls.preflight_path`, under `player_action_preflight_path.v1`, explicitly names
the `scene`, local `route` result and scalar `cost` from those qualifiers. Only successful,
untruncated paths of 2 to 1,024 finite three-dimensional points within map bounds are drawn.
The player-spatial bridge computes this drawing; full-scene preflight context is never exported.
Only map identity/revision, points, cost and found/truncated flags reach the renderer. Snapshot
hashes, evidence, query inputs, metadata and hidden geometry remain private. This declaration
is separate from query-based `map_preview` and cannot be combined with it. An action that
declares a preflight and none of `preview`, `map_preview` and `preflight_path` has nothing of its
own to draw, so a panel action's `spatial_preview` line stays.
Nested state and participant scene reads use the same visible membership as spatial
queries, including deterministic preflights. Mechanical metadata on visible rows stays
inside Ruleset evaluation so actor references and visible terrain costs remain usable;
renderer projections still expose only the closed public display record. Preview and
button-readiness checks use this view. Admission and execution recheck the full scene,
so an undisclosed obstacle or terrain cost can still change the committed outcome.
Required panel confirmation binds the known-scene parameters, selected intent, revision,
operation and package. Execution validates that same confirmation while retaining its
independently resolved full-scene route and costs. An undisclosed detour does not require
revealing the route or obtaining a different confirmation; changed intent and stale requests
remain refused.
For preflight-backed actions, the declared result card accompanies the existing safe
map drawing; a generic segment-distance card cannot replace the declared action cost.

SRD owns passage permission, using explicit `ally_state_ids`, Incapacitated (including
conditions that impose it), Tiny, and the two-category size difference. Friendly attitude
alone is insufficient. Declared Halfling Nimbleness also permits passage through a
larger creature; it grants neither an occupied endpoint nor relief from Difficult Terrain.
Creature-space intervals join the existing Difficult Terrain cost
union once; ally and Tiny spaces add no surcharge. The SRD budget qualifier allows
1e-9 foot of comparison tolerance and clamps the final charge to the remaining
budget within that tolerance. This prevents interval arithmetic residue from
denying the final movement or producing a negative budget. Route costs, positions,
physical dimensions and spatial-query geometry retain their original precision.
The ordinary action qualifies the requested endpoint before opportunity/environment subdivision. A subdivision may stop
temporarily within permitted space; the requested willing endpoint may not. Existing
source overlap can be left. Turn end applies Prone unless the mover is Tiny, larger than
the overlapping creature, immune to Prone, or has the existing source-owned space-sharing
exception. Mounted bodies retain their authenticated seat heights and receiver; teleport
and forced-relocation owners retain their existing semantics. Saved campaigns are not
converted. Declare or repair missing categories explicitly through the existing authoring path.

| Definition | Authored content and owning admission boundary |
| --- | --- |
| `ruleset_source` | Compact `ruleset-source.yaml`; Ruleset compiler and draft checker. |
| `package_runtime` | Expanded declarative runtime; shared runtime admission checks its supported effects, references and expressions. |
| `schema_admission_subset` | Admitted schemas for package tools, characters and world information; the supported subset is intentionally bounded. |
| `package_archive` | Package manifest and exact declared files; safe archive admission and package validation. |
| `package_draft_record` | Editable package record; package materialization supplies file identities and validates the result. |
| `package_content_declarations` | Typed content and source boundaries; package reference and ownership checks. |
| `ruleset_tests` | Saved Ruleset test scenarios; their format and actual game-loop test execution remain separate checks. Scenarios' scripted replies call tools directly, so scenarios run without the tool loader that live play may use: each request lists every tool offered so far and says which can be called. |
| `campaign_setting_knowledge` | Setting facts, secrets and reveal declarations; package and knowledge-reference admission. |
| `setting_character_requirements` | Setting-owned world fields, combined with its contained Ruleset's character requirements. |
| `gameplay_support` | Declared gameplay support and its limitations; package validation. |
| `campaign_plan` | `plan.json`; Plan, contained snapshot, starting-state, network and spatial admission. |
| `portable_plan_bundle_record` | Existing portable Plan record; safe bundle import and exact contained Setting admission. |
| `character_file` | Packaged playable Character File; exact Setting and contained Ruleset declarations, calculations and character rules also apply. |
| `character_profile` | Legacy unbound profile v1; profile check, immutable save and retained-source load. |
| `character_profile_v2` | Rich unbound profile v2; the same profile boundaries plus unique section IDs and safe inert asset references. |
| `inventory_holding` | Authored holdings; quantity, identity, ownership and the selected Ruleset's inventory contract also apply. |
| `panel_declaration` | Package UI surface declaration; package admission checks state/tool references. |
| `panel_layout` | Initial panel layout; layout admission checks placement and surface references. |
| `result_card` | Result presentation metadata; package admission checks tool names and public paths. |
| `spatial_scene` | Structured scene; spatial admission and later party-placement checks. |
| `tactical_grid_source` | Map source declaration; package and Plan spatial admission. |
| `interview_contribution` | Authored questions; owner-kind, question identity and reference checks. |
| `portable_campaign_export` | Existing campaign archive manifest; export/recovery codec, exact closure, excluded private content and integrity checks. A campaign started before 0.5 keeps the copy of each party card it saved, with any settings of another app the card held, and exporting it includes that copy. |
| `portable_campaign_export_v2` | Existing format-2 campaign archive manifest when saved thinking is explicitly included; requires `provider-private.jsonl` and the existing private-record codec. |

`character_creation` is contextual. In a character or Plan chat, retrieve it from
the saved exact Setting context. It returns participant schemas, complete initial
state schemas, ordered calculations, rule-validation requirements and Setting
world fields. Standalone source Ruleset identity alone cannot establish character
compatibility. A Setting contains its Ruleset snapshot; a Plan contains its Setting.

Setting lore bodies remain ordinary prose. A Setting's structured files and
package records use the definitions above. General workspace files and internal
database rows are not additional product authoring formats.

## Check, publish and repair

Use `check_ruleset_draft`, `check_campaign_setting_draft`,
`check_campaign_plan_draft`, `check_participant_draft`, or
`check_character_profile_draft` for the current artifact. These call the applicable
admission owners, preserve unfinished files, and do not publish or change a live
campaign. Structural success still requires the contextual checks listed in each
definition. Missing inputs or formulas need correction; no character choices or
mechanical defaults are invented.

Publication uses those same owners and exact bindings. A new saved copy does not
update an earlier source, adaptation or campaign. Compatible character reuse is
explicit: validate unchanged character data against the destination Setting and
save a distinct bound copy. Changed data requires explicit adaptation.

Safely readable invalid package and Plan imports can open a separate repair copy
through Fix with Builder. `check_import_repair` and `publish_import_repair` retain
normal admission. Archive safety failures cannot be bypassed by repair.

## What an update may change

A saved campaign keeps the Ruleset version it has until the player takes an update. The update is
refused when a saved campaign could hold or name something the new version no longer fits. For an
action's inputs the question is the same at every depth, for the input itself, the fields of an
object inside it and the items of a list: is every call that was valid before still valid?

| Change | A tool's own input | A field inside an input |
| --- | --- | --- |
| Stops being required | Accepted | Accepted |
| Optional one added | Accepted | Accepted where the object sets `additionalProperties: false` |
| Required one added, or an optional one made required | Stops | Stops |
| Optional one dropped | Accepted | Stops |
| Required one dropped | Stops | Stops |
| Choices added to a text, or its list removed | Accepted | Accepted |
| A choice removed from a list | Stops | Stops |
| Typed for the first time: any text gets a list, or a bare `type: object` gets its shape | Accepted | Accepted |
| Type changed, or a limit raised or lowered | Stops | Stops |
| `oneOf`, `anyOf`, `allOf` or `additionalProperties` changed | Stops | Stops |
| Description changed | Accepted | Accepted |
| A Sylvia annotation (`x-sylvia-gm-...`) changed | Accepted | Stops |

How an action works is not compared: its effects, costs, `pre_conditions` and narrative may change, and
so may the values in `definitions`. Actions, definitions and panels may be added. What a saved
campaign can name stays: public actions, definitions and their fields, procedures, resources and
panels. A source document the package cites may be added, and may have a new version and hash, as a
Ruleset's own `ruleset-source.yaml` and a Setting's own files have in every revision; one that goes,
or whose id, document id, media type or licence changes, stops the update.

A state schema (`state_schemas`) keeps everything but its `example`, which no campaign holds.

A character contract keeps its schema, its saved state fields and its `initial_state_calculations`.
The saved state may gain optional fields. `initial_state_validation` may change in any way, or come or
go: it checks a character being made, loaded from a file or placed in a new campaign, and never one
already in a campaign. So the new version's actions must still work for a saved character the new
check would refuse, such as one without a choice it now asks for. A stricter check can refuse an older
character file when it is loaded for a new campaign.

`initial_state_validation.replaces` lists authored fields the Ruleset works out itself when a character is made:

```yaml
replaces:
- set: {field: max_hp, value: rules._first_level_hit_points}
  condition: rules._first_level_hit_points > 0
  from: rules._first_level_hit_points_from
```

`value`, `condition` and `from` read what the calculations read, but no campaign state; `rules` holds what
the validation's `effects` worked out. Where the value differs from the written one, it takes its place, the
calculations run again, and whoever made the character is told both, and `from`: a text saying what the
value is made of, such as "10 + Con 2". New Campaign shows it beside the number. The field stays authored,
so no calculation may set it. A saved character, and a copy of one, keeps what it has; a Plan's own Character
File does too, and the draft check says where it differs. A package that uses
`replaces` names `character_replaces.v1` in `compatibility.requires`; a Builder draft does so by itself.

Two rows are exceptions to the question. A dropped optional input is ignored if a saved call still
passes it; a dropped field isn't, because a saved object is passed on whole. A value typed for the first time can be refused later, if a campaign saved one that the
new type leaves out, so list every value the old rules took.

The lines about what a version changes for the player (`player_changes`, below) may be added, changed
or dropped. Corrections to shipped characters may be added; a version that leaves out one the campaign's
own version has stops the update.

To retire a choice, don't remove it from its list:

- **A spell** on an input with `x-sylvia-gm-castable-spells` can be hidden: the Game Master sees only
  the spells a character can cast, so one that nobody can prepare isn't offered.
- **Any other choice** can't be hidden. Keep it in the list, leave it out of the control's `choices`,
  and refuse it with a `reason` in the tool's `pre_conditions`.

### An action kept but not offered

A public action can't go, but it can stop working. Keep its name, its inputs, its `capability`,
`writers` and `turn_statuses`; drop its `pre_conditions`; and make its first effect one that always
refuses, with an `error` that names the action to use instead:

```yaml
hire_crew:
  description: Take on crew at a port.
  parameters:
  - {name: ship, resolve: entity}
  - {name: hands, type: integer, minimum: 1, maximum: 20}
  effects:
  - require:
      condition: 'false'
      error: Take crew on with sign_articles. Name the ship and each sailor.
```

The Game Master isn't offered it, a call to it changes nothing, and every saved campaign can still take
the update.

Move what the action did to an internal tool the new action calls, and point everything that named it at
the new one: `model_decision_boundary` (`preparation` as well as `advancement`), other tools, and your
prompts. A name saved in a campaign's state is different. Keep that field's schema as it is, and have the
new action accept the old name.

**Removing it later** is safe only for a campaign whose own version already refuses it. One that goes
straight from a version where the action worked to one without it is stopped. Keep it for as long as
campaigns on such a version should be able to update.

## What a version changes for the player

A Ruleset may say, in its author's words, what each version changes for the player. Sylvia shows the
lines in the preview, before the player takes the update. In `ruleset-source.yaml`, newest first:

```yaml
player_changes:
- version: 1.2.0
  lines:
  - You can ring the bell twice.
- version: 1.1.0
  lines:
  - The bell rings louder.
```

It compiles to `ui/player-changes.json`, the same list as JSON. A package made without a Ruleset source
carries that file directly, linked in its content declarations like its other files.

- **Limits:** at most 20 versions, each once, with one to five lines of at most 200 characters. A line
  has no line break. This version's own entry, when there is one, comes first.
- **Keep the earlier entries.** A campaign may skip a version, and Sylvia has only the newest one's
  file to read. The player sees the list from the top down to the first version the campaign already
  has: the one it's on, or one that version's own file names.
- **It's optional.** A version without lines previews as it always did, and a file that breaks a limit
  shows nothing. Neither stops an update.
- **They're the author's own words.** Nothing checks them against what the version changes. Sylvia
  shows them as plain text, beside its own list of the changes.
- **They're in no standing prompt and no tool's description.** The Game Master and the Builder can open
  the file as they can any other file of the Ruleset.

The Ruleset check reports a finished package's file that breaks a limit as `player_changes_invalid`.

### Correcting a value on the characters that came with the game

A character's file is read once, when a campaign starts, so correcting the file changes only new
campaigns. A version may also correct the campaigns already being played, with `corrections` beside its
`lines`:

```yaml
player_changes:
- version: 1.3.0
  lines:
  - A ship's cook carries two ropes, as the book says.
  corrections:
  - characters: [stormy-crossing/cook, stormy-crossing/first-mate]
    reason: Cooks and mates started with one rope. The book gives them two.
    values:
    - {in: sheet, field: ropes, was: 1, now: 2}
    - {in: state, field: ropes, was: 1, now: 2, while: {borrowed: null, stowed: null}}
    - {in: state, field: ropes, was: 2, now: 3, while: {borrowed: true, stowed: null}}
    - {in: state, field: stowed.ropes, was: 1, now: 2}
    - {in: state, field: ropes, keep: true, while: {stowed.ropes: 1}}
  - characters: [stormy-crossing/cook]
    reason: The cook's six candles weren't counted with the ones they bought.
    values:
    - {in: state, field: candles, keep: true, while: {candles: null}}
    - {in: state, field: candles, add: 6}
```

- **`characters`** names shipped characters by their files' ids: a Campaign Plan's id, a slash and its
  character's id. The Ruleset check refuses an id without a Plan; only the twelve ready-made characters
  Sylvia itself has for SRD Lite go by their own. The campaign's own record of where each member came
  from decides. A character the player made, imported or copied has a file of its own, so no correction
  reaches it.
- **`values`** lists every place the value is kept: `in: sheet` is the character's record, `in: state` its
  entity in the campaign state, and `field` a name or a dotted path. All of them are read before any is
  written.
- **All or nothing.** Each place the character has must hold the `was` of the line that applies to it. Then
  all of them change. If any holds something else, or no line applies to it, nothing about that character
  changes and the player is told. If every place already holds its `now`, there is nothing to correct or to
  tell. A place the character doesn't have, such as the ropes of a storm that isn't blowing, is passed over.
- **`while`** is for a value an effect is changing: up to four fields of the same record and what each must
  hold, where null also means the field is missing. In the example, a borrowed rope counts on top. When
  several lines are about one place, the first whose `while` holds is the one that applies. The place of
  the first value of all needs a line without `while`.
- **`keep: true`**, instead of `was` and `now`, says the value belongs to an effect while the `while` fields
  hold, so it stays. In the example a storm sets `ropes` to whatever it likes and puts the sailor's own in
  `stowed`. Name the copy that comes back when the effect ends, as `stowed.ropes: 1` does. A character
  whose copy is missing or different is then left alone, instead of being right only until the effect ends.
- **`add`**, instead of `was` and `now`, is for a count the character should have had more of, when play has
  changed it since and no `was` fits everyone. The number is added to the one the character has by now. A
  missing value counts as 0, and the thing it is kept in is made when that is missing too. To leave a
  character without any alone, put a `keep` line first, as the cook's candles do. If the character has
  something else there, such as a text, nothing about that character changes and the player is told.
- **`reason`** is one plain line the player reads in the preview, with the character's name. No model is
  given it.
- **Limits:** at most 10 corrections in a version, 40 characters and 10 values in a correction, and 200
  characters in a reason, an id, a field or a text value. A value is text, a number or true or false.

The corrections compile to `ui/character-corrections.json`, by version, and the update takes the ones of
the versions the campaign hasn't had. Everything an update corrects is saved together with the new rules. A
corrected value the new rules or the character's own schema refuse is left as it was, and the player is told.
Unlike the lines, a correction can't be dropped once a version has it: keep every entry in later versions,
with its characters and fields. A campaign on the earlier version refuses a new one without them. A campaign
that skipped the earlier version can't notice, and would never be corrected. When `player_changes` reaches its
20 versions, make room by leaving out the oldest entry that corrects nothing. The Ruleset check reports a
mistake as `character_corrections_invalid`.

A campaign takes each version's corrections once. If a correction's `now` was itself wrong, correct it again
in a new version, with the wrong value as its `was`; changing the old entry reaches only the campaigns that
haven't had that version.

Once a campaign has a corrected value, Sylvia 0.4.2 and earlier can't open that player's saved campaigns.
They say the saved data is from a newer version.

### Moving what an earlier version saved

When a version keeps something in another place, every campaign's characters need it moved, also the ones a
player made. Name an internal tool as `after_update` in the runtime's `character_building` section:

```yaml
character_building:
  participant_kind: sailor
  after_update: settle_sailor
```

Sylvia runs it once for each saved character when the campaign takes the update, after any corrections, and
saves its result together with the new rules. The tool must change nothing when it runs again. What it may
do, and what happens when it fails, is in [character building](character-building.md#after-a-rules-update).
Sylvia 0.4.2 and earlier can't open the saved campaigns after it moved something, as with a correction.

## Who has a control, and where its choices come from

A panel action (a control) says who has it with `granted_when`: an expression over the
character, reading only `actor` (the participant's record) and `actor_state` (its entity).
A character for whom it is false isn't offered the control; write `"true"` when every
character has it. It answers "who has this", never "can it be done now": that is the
tool's own preconditions.

A control for whoever has a feature of some sort names what the feature does instead:
`"granted_when": {"answers": {"errand_roll": "oil"}}` is true for a character with any feature
(`character_features`) that answers at that moment with that change, whatever its `when` says. A
feature added later shows the control without a change to the panel. Whether it can be done now is
again another question: a tool of the control's `player_controls.preflight` may reach the moment and
`require` what it says, with the reason the player reads.

A newer control can stand in for an older one: `replaces` names the older control's `id` on the
same panel. A character is shown one of the two. The newer one takes the place when the character
has it and its tool is on offer (its `state_predicates` hold, counting the queued steps);
otherwise the older one stays and the newer one isn't shown. So a `granted_when` that is false,
or that can't be worked out, keeps the older button. A character without the older control is
shown the newer one like any other. This changes only what is shown: a step queued from the older
control still runs. Use it when a released control has to stay as it is for saved campaigns and a
better one does its work. The older control can't have a `replaces` itself, and two newer controls
may name the same older one. A package whose `replaces` names no other control on its panel isn't
built, so keep the older control when you replace it: a campaign can't take an update that drops
or changes one.

Each tool input the player picks gets a `choices` entry, one of:

- `from`, an expression giving the list of values, with `label` giving each value's player
  words (`value` is the value). The owner runs the tool's preconditions for each value, so each
  is offered with its own availability and reason. `where` says which values belong in the list at
  all, such as the carried items that are flags: an expression over the names `label` reads. A value
  for which it is false is left out; one it can't work out stays. Something a value doesn't have is
  null, so `value.size > 3` is false for a value with no size. It never says what can be done now:
  that is a precondition, whose reason the player reads. When the list can come out empty, give
  the tool a precondition that doesn't read the pick ("You carry no flag."), so the button says why
  it is off.
- `range`, a whole number between the expressions `min` and `max`. A `label` beside it says what the
  number picked is called where the step is named: `text(value) + ' times'`. Empty words leave it out,
  as for none of something; with no label it is the number.
- `text`, words of the player's own, at most the expression `max` characters.

A choice reads the character, `state`, `combat` and `definitions`. One that depends on another
input of the same control names it with `per`: its expressions then read that input by its name,
and are worked out for each of its values. `per` names an input a map gives (`spell`), or one
with a list of its own and no `per`. For a value where the choice gives no list, no bounds or no
length, nothing is asked. That input can't be called `actor`, `actor_state`, `state`, `combat`,
`definitions` or `value`, which every choice reads as something else. A point or direction picked on a map stays a binding.

The panel asks beside the control's button, in any panel. An input with a single value is sent
without asking, and a control whose inputs aren't all picked is off and says what is missing. The
owner takes only picks the control declares and offers at that moment, and all of them, whoever
sends them. In the
queue a step is named with its picks ("Toll: The Alarm, 2 times"). An input is called by its name in
words, without a `selected_` in front: `selected_flag` asks for the flag.

Before the player picks, a control is decided on what is already known: a precondition, check
or payment that reads an input still to pick, or a measured fact, is left to the check on the
pick, and everything else can refuse at once. So write a precondition per question ("has a
flag", "the mast is in reach") rather than one long condition: one that reads the pick can't
turn the control off beforehand.

Each precondition of a tool a control runs carries a `reason` beside its `error`: `error`
is the Game Master's words (it may name the input to change), `reason` the player's. Since a
player reads it, a `reason`'s `{placeholders}` name only the tool's plain inputs, fields of
the character the control acts for, and `definitions`: never another creature, the campaign's
state or the fight, whose hidden facts it would tell.

When the answer to a precondition is a [choice open outside a level](#a-choice-an-older-version-never-asked-for),
add `opens: between_levels` (optional). The control is off and shows the `reason`, and pressing it opens
that character's card of choices. In a panel that has a window of its own the control is only off, since
the cards are in the story. The ruleset check reports an `opens` without a `reason`, or in a Ruleset without
`between_levels`:

```yaml
tie_knot:
  pre_conditions:
  - condition: len(sailor_state.knots) > 0
    error: This sailor has no knots recorded yet.
    reason: Choose the knots you know first.
    opens: between_levels
```

A participant artifact with an entity-state schema names the state kind its entity is with
`entity_kind`; the ruleset check reports one that declares `state_kinds` and leaves it out. A
control is checked against the kind of every character who can see it,
and its tool's character input must have that kind.

```json
{"id": "raise-flag", "label": "Raise a flag", "intent": "raise_flag", "params": {},
 "bindings": {"sailor": "actor"},
 "granted_when": "actor_state.rank >= 1",
 "choices": {"flag": {"from": "actor_state.carried", "where": "value in state.flags", "label": "value"},
             "height": {"range": {"min": "1", "max": "definitions.flags[flag].mast"}, "per": "flag"},
             "motto": {"text": {"max": "40"}}}}
```

A newer version whose captain signals by the rules, beside the button that only gave the player
words:

```json
{"id": "ask-to-signal", "label": "Signal", "say": "I signal the shore.", "granted_when": "true"},
{"id": "signal", "label": "Signal", "intent": "signal_the_shore", "params": {},
 "bindings": {"sailor": "actor"}, "granted_when": "true", "replaces": "ask-to-signal"}
```

The panels draw these answers and hold no rules of their own: a character is shown the controls
it has, each open or off with the reason the tool gives. The steps waiting in the player's
queue count first: each runs on a copy of what the player knows, so what it spends and what it
gives (movement, another action, a resource) both hold for the next button, and nothing is
saved. A step that rolls dice, asks for a choice or hands the decision to someone else can't be
known before it runs, so only its tool's declared cost counts.

A campaign whose own version says nothing about who has a control takes the answer from the
newest later version of the same ruleset this copy of the app has, installed or shipped with
it, for the same panel and control, worked out on the campaign's own character. A shipped
version is only read; nothing is installed. It answers only who has the control; what it costs and whether
it can be used stay with the campaign's version. When no version answers, or the expression can't
be worked out for that character, who has it isn't known, and the control stays on show.

The ruleset check reports a missing or malformed `granted_when`, a `replaces` that can never take
the older control's place, a required input no params, binding or choice fills, a malformed choice, a missing `reason`, and a character
input of the wrong kind, each with its file, line and what to change. A package without
these declarations still installs and plays as before, with the findings listed.

## What a carried item is called

A panel with `renderer: inventory` names the items a character carries from the `item_names`
field of its data: each item's id and the name a player reads. An item without a name there is
shown by its id, written as words. The panel shows how many are carried after the name, when
that is more than one ("Javelin × 8").

A name may say where the number goes with `{count}`. Then the panel puts the number there, also
when it is one, shows none after the name, and marks the item as an amount: coins and other
things a player reads as a sum. An item the character's record gives no number for counts as one.

```json
{"kind": "object", "fields": {
  "characters": {"kind": "participants", "kinds": ["sailor"]},
  "item_names": {"kind": "literal", "value": {
    "rope": "Hemp Rope", "bead": "{count} glass beads"}}}}
```

`{count}` is the only placeholder a name has, and it is written once. The ruleset check reports
a name with any other, or with `{count}` twice, with its line: the panel would show it to the
player as written.

The characters Sylvia ships are held to the same list: each item in a shipped character's
`inventory` has a name there and a number in `inventory_quantities`, and an amount is a counted
item ("bead", 9), not an item of its own ("9 glass beads"). A player's own character isn't.

## What an award leaves, and an example campaign

Where a character's level waits for the Game Master to award it, two declarations let the checks
earn one without a Game Master:

- **`earned`**, in the runtime's `character_building.advancement`, says what an award leaves on the
  character once the next level is earned.
- **`example`**, on the package's `state_schemas` entry with the key `state`, is a made-up campaign's
  state. The character rules read it as `campaign`. It has to fit that entry's `schema`.

This Ruleset gives a sailor a mark at the end of each voyage. A rank costs one mark, and a
campaign can stop at a rank of its own:

```yaml
character_building:
  participant_kind: sailor
  advancement:
    level: state.rank
    maximum_level: '6'
    requires:
    - condition: state.unspent_marks > 0
      reason: '{character.data.name} has no mark to spend yet.'
    - condition: next_level <= campaign.voyage.highest_rank
      reason: This campaign goes up to rank {campaign.voyage.highest_rank}.
    earned:
    - set: {field: unspent_marks, value: state.unspent_marks + 1}
    choices: []
    apply: promote_sailor        # raises the rank and spends the mark
```

```yaml
state_schemas:
- key: state
  required: true
  schema:
    type: object
    required: [voyage]
    properties:
      voyage:
        type: object
        required: [highest_rank]
        properties: {highest_rank: {type: integer, minimum: 1, maximum: 6}}
        additionalProperties: false
    additionalProperties: false
  example:
    voyage: {highest_rank: 6}
```

Each calculation is `{set: {field, value}, condition}`; the condition is optional. It may read
`character`, `state`, `campaign`, `next_level` and `definitions`, and sets a field of the character's
state. The ruleset check reports an `earned` field that no condition of `requires` reads, since
such an award could never open a level.

Let the example allow every level your rules have: a level it closes is one the checks can't
play. A Ruleset whose levels need no award leaves `earned` out, and one whose character rules read
nothing of the campaign needs no `example`.

## The action that takes a level

`action`, in the same `advancement`, names the public tool that takes a level in play. For the sailor
above it takes the character, its state and the player's answers, and calls the tool that applies them:

```yaml
character_building:
  advancement:
    apply: promote_sailor
    action: take_promotion
tools:
  take_promotion:
    parameters:
    - {name: character, resolve: participant}
    - {name: character_state, resolve: entity}
    - {name: picks, type: object}
    effects:
    - call: promote_sailor
      params: {character: '{_character_id}', character_state: '{_character_state_id}', picks: '{picks}', chosen: '{chosen}'}
```

When the Game Master proposes the promotion, the action asks the player first. The engine gives it
`named`, one row per choice in the player's words (`choice`, `label`, `options`, `text`, `more`,
`nothing_left`), so the question can say "Wren is promoted; Pay: A share; New knots: Bowline, Sheet
bend."

[Character building](character-building.md#the-action-that-takes-a-level) says what the engine checks
before it, what it gives the tool, and how to ask the player first.

## What the level card starts with and shows

The player's card for a level is drawn from the choices, so there is nothing to lay out. Six optional
keys shape it. The sailor's Ruleset uses each:

```yaml
character_building:
  advancement:
    awarded_by: [finish_voyage]        # the card stands under this action's result in the story
    choices:
    - id: pay
      label: Pay
      pick: one
      default: "'share'"               # the answer the card starts with
      options:
        from: definitions.pay
        label: option.name
        aside: text(option.coins)      # a few characters at the option's edge
    - id: knots
      label: New knots
      pick: many
      count: {min: '2', max: '2'}
      recommended: definitions.first_knots   # [bowline, sheet_bend, clove_hitch, ...]
      last_resort: definitions.fancy_knots   # [monkeys_fist], when none of those is left
      options:
        from: definitions.knots
        label: option.name
        needs: if(option.builds_on == null, null, one(option.builds_on))  # picked with this one
```

- **`awarded_by`** lists public actions. The ruleset check reports a name that isn't one.
- **`default`** goes only where one answer is the usual one and taking it loses nothing. Never give one
  to a pick the character keeps, such as a skill or a knot: the button applies the level at once.
- **`recommended`** gives option ids, best first. A companion's card opens on them: the player sees
  every pick by name and takes all of the companion's waiting levels with one button. A Ruleset with no
  `recommended` list shows only the choices themselves. Recommend only what your rules carry out by
  themselves, and list more than one level needs, because knots already known are passed over.
- **`last_resort`** gives option ids to take once no recommended one is left. The card says "Nothing
  better is left" beside them and doesn't call them recommended.
- **`aside`** is text or null.
- **`needs`** gives a list of option ids or null, and only a choice with `pick: many` may have it.

The ruleset check reports a key in the wrong place and an expression that doesn't parse. One that gives
the wrong kind of value is reported when the choice is offered.
[Character building](character-building.md#the-level-up-card) has the whole of the card.

## A choice an older version never asked for

A new version of a Ruleset may ask for something at a level that characters are already past. Without
more, a sailor of rank 3 would never be asked for the knots rank 2 now teaches. `between_levels`
(optional) offers it outside a level, on a card of its own that the player may leave alone:

```yaml
character_building:
  between_levels:
    facts: count_missing_knots         # publishes missing: 2 for this sailor
    choices:
    - id: knots
      label: Knots learned already
      pick: many
      when: facts.missing > 0
      count: {min: '0', max: facts.missing}
      options: {from: definitions.knots, label: option.name}
    apply: learn_knots
    action: name_knots                 # public; the same inputs as a level's action
```

Only the card runs that action. The Game Master isn't offered it.

[Character building](character-building.md#choices-outside-a-level) says when the card shows and what
the engine checks.

## What a panel says about each character

A panel that shows characters can have lines worked out for each of them, such as a skill with its
bonus or a trait with what it does. Its data (a source of kind `object`) declares them in
`character_lines`, a literal: each group of lines under its id.

```json
{"kind": "object", "fields": {
  "crew": {"kind": "participants", "kinds": ["sailor"]},
  "character_lines": {"kind": "literal", "value": {
    "drills": {"label": "Drills", "from": "definitions.drills",
     "text": "value.label", "number": "actor_state.rank * value.weight",
     "note": "value.note", "marked": "value.id in actor.data.trained"}}}}}
```

- `from` is an expression that gives the group's rows, a list. `text` is a row's name. `number`
  (a number shown beside it), `note` (what it does, in a line) and `marked` (whether it stands out)
  are optional.
- Each is an expression over `actor` (the character's record), `actor_state` (its entity) and
  `definitions`; all but `from` also read `value`, the row.
- The page gets the finished lines by character id and group id, in place of the declaration, and works out
  no number itself.

A row without a name, a number or note that can't be worked out, and a group with no rows are left
out: nothing is shown as zero for want of an answer. The ruleset check reports a malformed group, an
expression that doesn't parse, one that reads another name and one that reads a field the
character's kind doesn't declare, each with its line.

The character sheet shows each group under its label, a row to a line. The group
`skill_proficiencies` stands in for the record's list of that name, among the character's
proficiencies: its numbers are bonuses, shown with their sign, and a marked skill is one the
character is trained in. All of it is shown as text.

## Whose side a creature on a map is on

A creature on a map can carry a side in `metadata.player.side`, and the map colours its token by it:
`ally`, `hostile` or `neutral`. A ruleset whose rules work sides out themselves names the rule in the
map's source, so the token shows the side the rules use:

```json
"sides": {"kind": "literal", "value": {
  "rule": "tell_the_boats_apart", "ally": "_ours", "hostile": "_theirs"}}
```

- `rule` is a tool of the runtime that needs no input. It runs on a copy of the campaign each time
  the panels are read, so it changes nothing. A roll, a question or any other effect that would
  change something makes it fail.
- `ally` and `hostile` name the two values it sets, each a list of creature ids: those on the player
  characters' side, and those against them. A creature on the map in neither list is neutral.

The rule's answer replaces what the body says. When the rule can't run, the map shows what is saved.
The ruleset check reports a rule the runtime doesn't have and one that needs an input.

## What a tool costs: resources and spends

A runtime's `resources` names each counted resource a tool can spend. A resource is a field
of a state kind (`kind`, `field`): an integer, or with `keyed: true` a map of integers, one
count per key. The engine owns the field. It spends it, refills it, refreshes it and states
the cost to the player; no tool's effects write it, except the tools the resource lists in
`granted_by` (a rest, a feature that gives it back). It never goes below zero: a cost the
holder can't pay refuses the action.

- `refresh: {at: turn_start, to: ...}` sets the count at the holder's own turn start, to a
  number or an expression over `actor_state` (the holder's entity).
- `refill: {from, spend, gives}`: paying with none left first converts `spend` of resource
  `from` (same holder, not itself refilled or keyed) into `gives`, a number or an expression
  over `actor_state`. A list of two or more is tried in the order written: the first source
  that can pay is the one converted.

A tool's `spends` lists what it costs. Each entry is a payment, `{resource, amount, holder}`,
or `one_of`, a list of payments of which the first the holder can pay pays, in the order
written; the player doesn't choose which. `holder` is the tool input holding the resource,
and its `kind` must be the resource's. `amount` is a positive number, an integer input of
the tool, or an integer measured fact the tool declares (`x-sylvia-gm-fact`, such as the
length of a path). A keyed resource's payment names the input that picks the count in `key`.

A payment may say when it applies: `when` is a condition over the tool's inputs (an entity
input's fields included, the holder's among them) and `definitions`. A payment whose `when` is
false is no part of the cost: it isn't charged or stated, and `one_of` passes over it. An
amount that works out to 0 is the same. A `one_of` in which nothing applies costs nothing; one
in which something applies but can't be paid is unpaid.

```yaml
resources:
  stamina: {label: Stamina, kind: sailor, field: stamina,
            refresh: {at: turn_start, to: actor_state.max_stamina}}
  shots:   {label: Loaded shot, kind: sailor, field: loaded_shots,
            refill: [{from: surge, spend: 1, gives: 1},
                     {from: stamina, spend: 1, gives: actor_state.hands}]}
  surge:   {label: Surge, kind: sailor, field: surge, granted_by: [take_shore_leave]}
  nerve:   {label: Nerve, kind: sailor, field: nerve, granted_by: [take_shore_leave]}
tools:
  brace:
    spends:
    - one_of:
      - {resource: nerve, amount: 1, holder: sailor}
      - {resource: stamina, amount: 2, holder: sailor}
    - {resource: shots, amount: 1, holder: sailor, when: stance == 'covered'}
```

The ruleset check reports a resource that isn't an integer field of a declared kind, a
give-back tool that doesn't write it, a refill entry an earlier one always comes before, a
spend of an undeclared resource or with a holder, amount or key the tool lacks, a `when` that
doesn't parse or reads anything but the tool's inputs and `definitions`, a tool that writes a resource's field outside its cost, and a
control that still states its own `cost`. These can't be declared yet, and each is a
finding that says so: a resource shared by a party or side (held by `state` or `combat`), a
refresh at any time but the holder's turn start, and a refill from a resource that is
itself refilled. A package without `resources` spends and refreshes through its own tools,
as before; a package never does both.

### Spending in play

The engine checks and takes a tool's cost only on a run someone decided: a player's action,
a Game Master's call, a queued step or the automatic turn end. Its preconditions pass first;
then a cost the holder can't pay refuses the action in the player's words ("Not enough Nerve
or Stamina left", or "No Nerve left" when one is all it takes), and one it can pay is taken
before the tool's effects run, so the effects see the counts already paid. A tool refused after paying, by its own effects, spends nothing:
nothing it did is kept. A tool run from another tool's effects, a procedure, a trigger or a
deferred call never pays, so a tool with `spends` that another tool or a procedure calls is
a finding: put the cost on the tool the player or Game Master runs. A tool that states its own
`spends` answers for the tools it calls, and `spends: []` says that running it costs nothing.

### Turn starts

A resource refreshed at `turn_start` needs the ruleset to say which tools begin a turn, in
`action_guarantees.boundaries.turn_start`, each with the input naming whose turn it is (an
input whose `kind` is a declared entity kind). When one runs and its preconditions pass, on
any run, the engine refreshes that holder's `turn_start` resources before its effects. A
Builder source may declare `action_guarantees` at the top level; its inputs then carry their
roles (a `choice` input is the player's choice, a `gm_judgment` one the Game Master's ruling).

```yaml
action_guarantees:
  format: 1
  boundaries:
    turn_start: [{tool: stand_watch, holder: sailor}]
    fight_end: [end_watch]
```

Turns are running from the first turn-start run until a `fight_end` run: the engine keeps
that in the combat state's `turns_running`, which a ruleset may read but not declare. While
turns aren't running a `turn_start` resource costs nothing and isn't checked; every other
resource is spent as stored. A `fight_end` run refreshes every entity holding a `turn_start`
resource's field, so no other kind may keep a field of that name for something else. A
count is written only when it changes, and a `turn_start` resource whose field is absent
reads as its refresh, so creating a holder needn't write it; an absent field of any other
resource reads as 0.

The ruleset check reports a resource refreshed at `turn_start` in a runtime that declares no
turn start, a turn start whose holder has no declared kind, a tool with a cost that another
tool or a procedure calls, and a per-turn field another kind holds for itself.

## What a character has: features and moments

A runtime's `character_features` declares what characters have because of who they are (a class, a
trade, a pick) and what each of those does. The engine finds which features a character has and
combines what they do; a tool never lists them, and a new feature needs no change to any tool.

- `kind` is the state kind of the characters and creatures that hold features.
- `sources` names the lists that say what they have. `from` reads the list, over `actor` (the
  participant's record) and `actor_state` (their entity); null is an empty list. `id` reads one
  row's id, a text, and `level` how far the holder is in it, a whole number, both over `row` as well. A lookup by the row that
  finds nothing (`actor.data.guilds[row.id]`, for a holder without a guild) is no id. `names` is optional: the
  `definitions` table whose keys are the ids that exist, so a misspelt one is found.
- `moments` names the points in the rules where features may speak. `gives` says what the tool that
  reaches the moment tells them: a list of the texts a value can be, or `text`, `number`, `boolean`,
  `list` or `object`. `changes` says what they may change and how several answers become one: `any`,
  `sum`, `highest`, `lowest` or `list`.
- `features` names each feature: its `label`, and `text`, a sentence that tells the player what it
  does (the ruleset check reports one without it). `held_by` says who has it, `{<source>: <id>}` with the least
  `level` where one is needed; of a list, the first the holder meets counts, so a feature never
  speaks twice. `answers` says what it does `at` a moment, `when` a condition holds. A list of
  answers speaks to several moments, or differently at one.

A tool reaches a moment with the `moment` step. `holder` is the input of the tool whose features
speak, an entity of the section's `kind`; an optional input left out is nobody. `gives` supplies
exactly what the moment declares. The result is kept in a private `store_as`: each change by name,
and `said`, the labels of the features that spoke, in the order they are declared.

```yaml
character_features:
  kind: courier
  sources:
    trade: {from: actor.data.trades, id: row.id, level: row.rank, names: trades}
    knack: {from: actor_state.knacks, id: row}
  moments:
    errand_roll:
      gives: {errand: [deliver, search, sneak], after_dark: boolean}
      changes: {bonus: sum, reroll_ones: any}
  features:
    night_eyes:
      label: Night Eyes
      text: You see in the dark, and errands after dark go better.
      held_by: {trade: lampwright, level: 3}
      answers: {at: errand_roll, when: after_dark, changes: {bonus: level // 3}}
    light_feet:
      label: Light Feet
      text: You sneak well.
      held_by: [{trade: runner, level: 2}, {knack: light_feet}]
      answers: {at: errand_roll, when: errand == 'sneak', changes: {reroll_ones: true}}
tools:
  run_errand:
    effects:
    - moment: {name: errand_roll, holder: courier, gives: {errand: errand, after_dark: state.dark}}
      store_as: _features        # _features.bonus, _features.reroll_ones, _features.said
```

An answer's `when` and its changes read what the moment gives, `actor`, `actor_state`, `level` (the
holder's in the source that gives them the feature, 0 where the source has none), `definitions`,
`state` and `combat`. They don't see the tool's own variables, so a feature works the same from
every tool that reaches its moment. A change's text is a formula or plain text by the rule for any
value: it is a formula when it reads one of those names, and the text itself otherwise. The check
asks for quotes round a text it can't tell from a mistyped name. The step's own `gives` are values
of the tool, and read the tool's names.

`actor` is null for a creature that has no participant record, and a given value may be null too.
A comparison with null is safe (`actor == null`); a sum, `len()` or a lookup in it can't be worked out.
Where a tool has no value to give, give one of the declared type that says so (0, false, a text the
moment lists) rather than null.

Null says nothing, and neither does false for `any`, 0 for `sum` or an empty list for `list`: such a
feature isn't in `said`. When no feature speaks, `any` is false, `sum` is 0, `highest` and `lowest`
are null and `list` is empty. `said` holds the labels as the package's author wrote them, so a page
shows them as text and never as markup.

When an answer's `when` or one of its changes can't be worked out, or a change isn't what the moment
takes (a text for a `sum`), that answer says nothing at all and the other features still speak. The
action goes ahead, and the gap is told like any value a rule can't work out: on the player's card, in
the Game Master's result, and in the private record, which names the feature. A source that can't be
read gives no features and is told the same way. A tool that says `failed_values: refuse` is refused
for a feature's gap as for its own, once one of its steps reads a change the feature would have made.

The step rolls nothing and changes nothing, so a control's `preflight` may reach a moment too: the
control then greys out for a character whose features don't allow it.

A package with the section names `character_features.v1` in `compatibility.requires`; a Builder
source gets it by itself. A Sylvia from before the section then refuses to import the package by
naming that, instead of calling its runtime invalid.

The ruleset check reports a feature held through a source or an id that doesn't exist or through
two sources in one entry, a source that reads no list or a level that is no number, an answer at
a moment or with a change that doesn't exist, a change of another type than the moment takes, a
comparison with a text the moment never gives, a read of a field no kind declares, a step whose
holder can't hold features, that gives more or less than the moment says or a value it says it never
is, a moment no tool reaches, and a tool that reads something from the result that
the moment doesn't give back.

### Features that are used

A feature the player or the Game Master uses has a `use`. One tool uses them all, so a new one adds
no tool. The section names that tool and says how the ruleset tells time:

- `uses` names the `tool`, its input for the `holder` who uses the feature, and its input for which
  `feature`: an enum of exactly the ids that have a `use`.
- `clock` is for uses that last. `now` reads the time, a whole number that only grows, over `state`
  and `combat`; `minute` is how much of it a minute is, and `round` a round of turns; `turns` is the
  holder's field that counts the turns they have started; `turn_of` reads whose turn it is, an
  entity's id or null.
- `periods` names the stretches of play a use can be limited to (a rest, a night, a turn). `back` is
  when a use returns, in the player's words.

A `use` holds any of these:

- `picks`: the tool's inputs that whoever uses this feature picks, each written as a control's
  [`choices` entry](#who-has-a-control-and-where-its-choices-come-from): `{from, label}` or
  `{range: {min, max}, label}`. Each is an optional input of the tool (`required: false`), needed by the
  features that pick it. `needs`, `spends` and `steps` read it by its name, and `needs` says which
  values are refused.
- `chosen`: the tool's inputs that the panel gives from what the player chose on it, such as a
  creature on a map, each with the player's words for when nothing is chosen yet:
  `{friend: Choose who to shine it at first.}`. Like a pick, each is an optional input of the tool.
- `needs`: what must be true, each a `condition` over the tool's inputs with the player's `reason`,
  and the Game Master's `error` where that differs.
- `spends`: what it costs, written as a tool's `spends`. The one who uses it pays.
- `limit`: how many `times` `per` period. `times` is a number, or an expression over `actor`,
  `actor_state`, `level` and `definitions`.
- `lasts`: `{minutes: 10}` on the clock; `{turns: 1}`, to the start of the holder's turn that many
  turns on; `{turn_ends: 1}`, to that turn's end; or `{this_turn: true}`, to the end of the turn it is
  used in, whoever's that is. What lasts turns ends when turns stop, and
  isn't back when they start again. Used while nobody takes turns,
  it lasts that many rounds on the clock, where `round` says how long one is. A number may be an
  expression as for `times`.
- `keeps`: which of its `picks` and `chosen` it remembers for as long as it lasts, one name or a list
  of them. Its own `answers` read them as `kept`, so a shape somebody takes speaks for the shape they
  picked. Each is null when a step started the feature.
- `steps`: what it does, written as a tool's `effects`. They read the used feature as `_feature`, its
  `id`, `label` and `level`, and run once it is paid for, counted and in effect.
  Everything a tool worked out is kept in the action's saved result, such as whose turns a fight has.
  When some of it isn't the player's to know, end the steps with a `publish` of what the card reads.

A feature that lasts answers its moments only while it is in effect, for whoever it is in effect on.
What its holder has all the time is a feature of its own.

What a use does to somebody else is a feature of its own too: one with no `use` and a `lasts` beside
its `held_by`, which nobody uses and a step starts on whoever it reaches:

```yaml
    dazzled:
      label: Dazzled
      text: Spots dance before your eyes, and errands go worse for a while.
      held_by: {trade: lampwright, level: 2}
      lasts: {minutes: 1}
      answers: {at: errand_roll, changes: {bonus: -1}}
```

`held_by` may add `while`, a feature that must be in effect on the holder: `{while: hooded_lamp}`, or
`{trade: runner, level: 3, while: quick_step}`.

```yaml
character_features:
  uses: {tool: use_knack, holder: courier, feature: feature}
  clock: {now: state.ticks, minute: 2, turns: turns}
  periods:
    night: {back: when the next night falls}
  features:
    flare:
      label: Flare
      text: Burn a measure of oil to light up the dark street.
      held_by: {trade: lampwright, level: 2}
      use:
        needs: {condition: state.dark, reason: It isn't dark yet.}
        spends: [{resource: oil, amount: 1}]
        steps:
        - set: {field: state.lit_by, value: _courier_id}
    hooded_lamp:
      label: Hooded Lamp
      text: Light a lamp only you see by.
      held_by: {trade: lampwright}
      use:
        limit: {times: 1 + level // 3, per: night}
        lasts: {minutes: 10 * level}
    lamplight:
      label: Lamplight
      text: A steady light while your hooded lamp burns.
      held_by: {while: hooded_lamp}
      answers: {at: errand_roll, changes: {bonus: 1}}
    share_oil:
      label: Share Oil
      text: Pour some of your oil into a street's lamp.
      held_by: {trade: runner}
      use:
        picks:
          street: {from: definitions.streets, label: "'The ' + value"}
          measures: {range: {min: '1', max: actor_state.oil}}
        spends: [{resource: oil, amount: measures}]
        steps:
        - set: {field: state.lit_by, value: street}
    moth_shape:
      label: Moth Shape
      text: Become a moth you know for a while, and sneak as quietly as it flies.
      held_by: {trade: lampwright, level: 3}
      answers:
        at: errand_roll
        when: errand == 'sneak'
        changes: {bonus: 'definitions.trades.lampwright.quiet[kept.moth]'}
      use:
        picks:
          moth: {from: definitions.trades.lampwright.moths, label: "'The ' + value + ' moth'"}
        lasts: {minutes: 10}
        keeps: moth
```

The engine checks that the holder has the feature and a use of it left, before anything `needs`
names, and says so when they don't. Two steps move what it keeps:

- `period: {name, holder}` begins a period for a holder: their uses limited to it come back. Every
  period has a step that begins it.
- `feature: {action, holder, feature}` does one of three things. `start` puts a feature in effect on
  the holder without using it, `end` ends it, and `give_back` returns `uses` of it, 1 unless it says
  another number and never more than were spent. `from` names whose feature it is, and how long it
  lasts is worked out over them: a creature is under one use of a feature by each creature at a time.
  Without `from`, `start` takes the holder's own and `end` ends it whoever's it is.

What was used and what is in effect are saved on the holder, in two fields its kind declares when a
feature needs them. Only the engine writes them.

```yaml
state_kinds:
  courier:
    properties:
      feature_uses: {type: object, additionalProperties: {type: integer}}
      features_in_effect:
        type: array
        items:
          type: object
          properties:
            feature: {type: string}
            from: {type: string}
            until: {type: integer}
            turn_of: {type: string}
            until_turn: {type: integer}
            through: {type: boolean}
            kept: {type: object}
```

`kept` is needed only where a feature has `keeps`.

One control on a panel gives every one of these features its button. It says `per_feature: true` in
place of `granted_when`, runs the tool in `uses` and binds that tool's `holder` to the character:

```json
{"id": "use", "label": "Use a feature", "intent": "use_knack", "params": {},
 "bindings": {"courier": "actor"}, "per_feature": true}
```

A feature that takes something `chosen` has its button where that is chosen. A control on a map binds
it beside the character, and stands for the features that take exactly what it binds:

```json
{"id": "aim", "label": "Use a feature on somebody", "intent": "use_knack", "params": {},
 "bindings": {"courier": "actor", "friend": "target"}, "per_feature": true}
```

Each panel then has a control for each of its features with a `use`, in their order: `use.flare` with
the label "Flare". A character is shown the ones it has, each open or off with the reason, and a use
already in the player's queue counts as made. A feature added later has its button without a
change to the panel. Such controls don't count towards the most a panel may declare.

A `use` may name an older control that its own takes the place of, on a panel that has both that one
and a `per_feature` control: `use: {replaces: lamps, …}`. The feature's control then says `replaces:
lamps`, and several features may name the same older control. Name one that is used for a character:
both would be shown beside one that isn't. The older one stays in the package, so a campaign that began
with it still updates.

The ruleset check reads a use as part of the tool that runs it, and reports a mistake at the
feature. It also reports a feature the tool's input leaves out, a limit whose period doesn't exist
or never begins, a length of time the clock can't tell, a `while` that names a feature that never
lasts, a feature that does nothing, a missing saved field, a `per_feature` control that runs another
tool or fills in what each feature fills itself, a used feature no such control stands for, and a use
that replaces no older control on such a panel.

### Turn ends, and the player's say

Sylvia stops a reply before another turn begins once the player is owed a say: when the rules pass
the turn of a character the player controls, and when a creature the Game Master plays would take a
second turn since the player last wrote or pressed something. For the first, a ruleset names the
tools that end a turn:

```yaml
action_guarantees:
  format: 1
  boundaries:
    turn_end: [end_watch_turn]
```

- **Say whose turn it is** with `model_decision_boundary` (`active_actor`, `actor_entities`,
  `participant_control`). A turn is open while its actor is the active one and a tool in `turn_end`
  is offered, so offer that tool only then.
- **Say when a character is out of play for good** with `model_decision_boundary.out_of_play`:
  `{field: afloat, equals: false, says: {one: is lost at sea, several: are lost at sea}}` names one field of the
  character's own state, the plain value it then has, and what the page says of it after one name and after
  several. Each is one line of at most 80 characters, with no full stop at its end. Once every character the
  player controls is out of play, the page tells them so ("Ann is lost at sea."), and that they can write to the
  Game Master or start another campaign from Home. Without it the page says nothing about it. Sylvia GM 0.4.2
  and older refuse a Ruleset that has the field.
- **When the rules decide a whole turn by themselves**, such as a roll for someone who can't act,
  begin that turn like any other, then take the step as a required engine transition of its own.
  Sylvia sees the open turn close and stops there.
- **A turn passed inside the end of another's** is never open, so Sylvia sees it only when a turn
  comes up again: the reply stops at the first creature whose turn returns. No reply passes one
  character's turn twice, but it may go on to the creatures after them.
- **A creature that acts inside another's turn**, such as one made to flee, has no turn of its own for
  it while the engine keeps the turn order: name it as the active actor and leave the order as it is.
  A creature has one turn a round, so a ruleset that keeps `combat.round` may also hand the turn itself
  to another creature, such as a mount, and take it back: in the same round that is still one turn.
- **A side that acts as one**, in the order the Game Master chooses, has no turn that returns.

A ruleset that names no `turn_end` keeps the second stop only while the engine keeps the turn order
(`advance_initiative`), and never has the first.

## Rich unbound profiles

V1 and v2 have distinct published definitions. A v1 source keeps its original
schema, canonical identity and hashes; reading or editing it never silently adds
v2 fields. V2 requires only `format_id`, `format_version`, `name` and `summary`.
Its optional areas are:

| Area | Meaning |
| --- | --- |
| `identity` | Aliases, pronouns and the original identity. |
| `biography`, `relationships` | Description, personality, appearance, voice, original history and addressable relationships. |
| `portrayal` | Scenario, context and portrayal guidance. |
| `greetings` | Default greeting and ordered alternative/group greetings. |
| `dialogue_examples` | Addressable examples with exact text and optional context. |
| `lore` | Addressable entries, original IDs, keys, ordering, enablement and metadata. |
| `metadata` | Creator/source notes, tags, revision, languages, dates and multilingual notes. |
| `assets` | Named inert references; HTTP(S) with a hostname and no credentials, bounded relative `card://` identities, or `asset:sha256:` followed by exactly 64 lowercase hexadecimal digits. |
| `foreign_configuration` | Bounded typed JSON labelled `preserved_only`. Stored for the player and never sent anywhere: no model or new campaign is given it. |
| `import_source` | Optional exact source provenance, when present; external conversion is a separate workflow. |

Keep supplied text, order and identifiers. Omitted, empty and disabled values have
different meanings. Section IDs must be unique within each addressable collection.
Profiles remain unbound and cannot be placed directly in a party. Adaptation uses
the target Setting and contained Ruleset's normal character tools and checks.

Retrieve exact sections or a lore/dialogue/relationship/asset ID with
`read_character_profile_section`. Use `open_character_profile` for a complete
guarded workspace copy; ordinary version-checked file editing then publishes a
distinct source. JSON source and canonical bytes are bounded to 256 KiB and 32
nesting levels; individual sections and arrays have their declared schema limits.
A section response is bounded to 64 KiB. If larger, request an addressable entry
or open the complete workspace copy. Limits produce errors and never truncate.

Greetings, scenarios and examples are reference material. They are not played
history. Foreign prompts, macros, regex and scripts remain inert; no expansion,
fetch, execution, provider-policy change or tool authority follows from them.
Narrative abilities do not grant mechanical powers.

## Grouped piece tables

A panel can select `renderer: piece_table` with the ordinary `state`, `literal`, or
composed source declaration. Its source resolves to a closed version-1 object:

```json
{
  "format": 1,
  "title": "Relay console",
  "status": [{"label": "Cycle", "value": "3"}],
  "areas": [{
    "id": "relay", "label": "Relay", "position": "center",
    "groups": [{
      "id": "route", "label": "Route", "visibility": "public",
      "pieces": [{"id": "a", "label": "A", "detail": "Online", "emphasis": "accent"}]
    }]
  }]
}
```

Use each of `top`, `left`, `center`, `right`, and `bottom` at most once. Narrow
panels stack areas in declaration order. Each area contains ordered groups, and
each group contains ordered pieces. Status values and all labels are plain text.
Pieces may use `normal`, `accent`, or `muted` emphasis. There is no package HTML,
JavaScript, remote asset loading, or renderer-owned gameplay state.

An owner-only group sets `visibility: owner` and `owner` to an admitted participant
identity. The owner resolves viewing identities through the Ruleset's existing
`model_decision_boundary.participant_control` declaration and canonical participants,
independently of whose turn it is. Missing control declarations reveal no private
pieces. A concealed group exposes its label and, only with `show_count: true`, its
piece count. Neither the hidden pieces nor the original source are sent to the UI.
Public metadata must itself be suitable for all viewers.

A piece may reference `action_id`, the identity of one of this panel's declared
actions. This renders an ordinary action button. An action can declare
`bindings: {selected_piece: piece}` to bind the clicked piece's opaque identity
to its `selected_piece` tool parameter. The owner resolves the identity from the
current permitted table and checks that the piece advertises that action. Hidden,
missing, or differently bound pieces and extra selection fields are rejected.
The selection cannot replace fixed parameters or bypass existing revision,
capability, player-control, or command admission. Availability checks are specific
to the selected piece; the Ruleset still decides whether that move is legal.
Avoid private values in action declarations: declarations are public presentation.
The Ruleset still computes legal actions, scoring and state transitions. Invalid
tables show an unavailable message with no table controls.

Limits are five areas, 16 status values, 64 groups total, 256 pieces per group,
1,024 pieces total, and 256 UTF-8 bytes per label. Piece identities are unique
within their group; area identities and positions are unique within the table.
The synthetic `tests/fixtures/piece-table/signal-console.json` demonstrates a
non-Mahjong composition with private programs and a public route.

## The levels a Plan runs between

A Ruleset may say where its starting state keeps the level a campaign starts at, and the highest its
party can reach: `starting_level`, and `maximum_level` beside it, on one `state_schemas` entry. Each is a
path of at most 16 segments inside that key's value, such as `["advancement", "starting_level"]`. New
Campaign then shows the levels each Plan's own `initial_state` sets: "level 2", or "levels 1 to 8" where
the highest is above the first. A Ruleset that doesn't declare them, and a Plan that sets no whole number
there, show none. The paths aren't part of the state's schema, so adding them changes no saved
campaign's contract.

## Private collections and public results

`state_schemas` defaults to `visibility: public`. An engine-owned root declares
`visibility: engine` and requires `private_state.v1`. Canonical mechanics and saves
retain it; desktop snapshots, mutation history on the desktop wire, general GM context
and the ordinary current-state reference exclude it. A Ruleset may declare a bounded
panel projection and the existing active-actor decision scope for permitted views.
Fresh GM context includes that permitted decision scope, taken with public state
from the same revision, including when a session resumes before its first action.
Rulesets without private roots retain their existing GM context payload.
The optional `actor_participant_field` binds a seat entity to a canonical participant;
it does not accept a viewer identity from the client.

An explicit `model_decision_boundary.isolated_participant` declaration opts into
`isolated_participants.v1`. It declares `instructions`, actor-relative
`observation_path`, optional `persona_path`, `actions_path`, and a
`public_observation: {namespace, key}` state reference. Paths contain at most eight
identifier segments. Instructions and persona are bounded to 8 KiB each; the
serialized observation envelope is bounded to 128 KiB. The action list contains
at most 256 closed offers `{id, label, operation, arguments}`. Operations and
arguments must match this exact primary package's admitted catalog and schema.

The configured provider receives only that actor's envelope and compatible own
history. Its sole proposal tool selects an offered `action_id`; the host supplies
the actor, turn, package, revision, operation and arguments. Ordinary engine
admission still decides legality. Every public action in an opted-in Ruleset must
explicitly `publish` its public result. GM context receives the declared public
observation and committed published results while retaining campaign dialogue.
Raw offer arguments, private state and participant native continuations stay out
of GM history. Save/reopen retains valid actor-owned history; unavailable private
history starts fresh without falling back to GM messages. Packages without this
opt-in retain ordinary GM and side-scope behavior.

Required non-choice engine transitions run before participant dispatch. After each
commit, the host refreshes the catalog and state before constructing an actor
envelope. An OOC-only player message leaves opted-in gameplay pending: GM reference
and Campaign File work remain available, while automatic gameplay and participant
decisions wait for a gameplay input. Stop/redirection uses the ordinary session
interruption path and retains any already committed results.

On the ChatGPT-account and OpenRouter routes, fixed authority instructions precede
reusable owned history; labelled fresh application data follows it, with current
engine state last. The final participant observation similarly follows that
participant's own history. `select_actor_action.action_id` has a stable bounded
string schema; current offers stay in the latest observation and are validated
against the immutable host envelope. Other admitted tools retain their current
authorization boundaries, including changing eligible secrets or operations.

This ordering is a provider-wire projection after logical recovery and working
context selection. Saved history and the event loop retain their original roles,
chronological task boundaries and receipt ownership. A completed prior Campaign
File disposition cannot settle a new direct-action response. Structured values
in direct-response, GM/player-boundary, opening and interruption controls move
to matching `*_VALUES` records; their fixed directives retain the system role.
The prefix is stable for changes to those values within the same workflow and
tool contract. Different GM/player or recovery workflows, corrective controls,
Ruleset instructions, model/provider choices and authorized tool availability
can legitimately change it. This is not universal instruction invariance.

OpenRouter receives an opaque `session_id` derived from the campaign, session,
package and configured model/provider compatibility, plus the stable actor for
participant contexts. Revisions, turn IDs, offer IDs and display names do not
enter that routing identity. No backend provider is pinned. ChatGPT continues to
use application-owned history and ephemeral App Server threads; supported state
and control values follow reusable history instead of fixed instructions. Compaction notes remain
fallible historical data and preserve the player's latest correction exactly.

Cache read/write usage is nullable: missing fields are unavailable, while a
reported zero remains zero. ChatGPT uses the matching thread/turn's latest
`tokenUsage.last`, never additive `total` notifications. OpenRouter usage reads
`cached_tokens` and `cache_write_tokens` from returned token details. Session and
model totals include counts of requests that reported each cache field. These
are observed token counts, not a guarantee of cache hits, billing discounts or
ChatGPT allowance savings.

Engine-private action arguments remain canonical in storage for ledger integrity.
Desktop/player snapshots and public replay projections omit those arguments;
this does not alter the saved action, its receipt or its idempotency identity.

An expression may choose between two values: `if(condition, a, b)` gives `a` when the
condition is true and `b` otherwise. It takes exactly three arguments, and works out only the
value it gives, so the other may read something that isn't there. "True" is the one rule the
language has, the same for a step's `condition`, a precondition, a payment's `when`, `and`,
`or` and `not`: null, false, 0, empty text, an empty list and an empty object are false, and
anything else is true. A field written with an `if` whose values have different types is
written with both. For example, a sailor who is winded has one shot, and any other as many as
they have hands:

```yaml
refill: {from: stamina, spend: 1, gives: "if(actor_state.winded == true, 1, actor_state.hands)"}
```

An expression may read one record of a list: `lookup(list, key, value, field, default)` gives
`field` of the first record whose `key` equals `value`. It gives `default` when the list is null,
when no record matches and when the matching record has no such field; a field that holds null is
given as null. `key` and `field` are text, and all five arguments are given. Anything but a list
of at most 1024 items is refused. For example, a control for sailors who have trained as a pilot
to the second rank, where a sailor's training is a list of `{id, rank}`:

```yaml
granted_when: lookup(actor_state.training, 'id', 'pilot', 'rank', 0) >= 2
```

A value a tool, a procedure or a character's creation rules writes is a formula or plain text.
**Text is a formula when it reads a name its rule has**; anything else is the text itself. A rule
has the inputs it declares or is passed, the names its steps set, the names it compares with
something (`mood == null`), and the names the engine gives every rule (`state`, `combat`,
`definitions`...). So with a `mood` input, `mood` gives what the caller chose, while `hostile` and
`fire-bolt` are text. A word with hyphens is a subtraction only when each of its parts is a number or
a value the rule has, so `mood-ring` and `combat-medic` are text too. If the rule has both a `damage`
and a `bonus`, `damage-bonus` is a subtraction: write `'damage-bonus'` if you mean the word, and
`damage - bonus` if you don't. The Ruleset check warns about each one. Quotes make anything text:
`'mood'` is the word. The names are read from the rule as it is written, so the same text means the
same thing each time the rule runs.

A formula that can't be worked out gives nothing (null), and so does a name the rule has but hasn't
set. (A `.field` that isn't there is null too, and no mistake: `state.weather` before anyone sets it.
A `[key]` that isn't there is a mistake.) The action goes on. It is never the formula's own text, and
never silent: the action's private record names the rule, the value and the reason, the player's card
and the Game Master's result say that part of the rule couldn't be worked out, and a Ruleset test that
meets one fails and names it.
(When the value only goes into one of the action's own `_` names, the card doesn't mention it; the
record and the test still do.) A `{name}` with no value leaves nothing in the text, the same way.

An action that must be right or not happen at all, such as one that writes a character's new level,
says `failed_values: refuse` beside its `effects`. Then a value that can't be worked out, in that tool
or in anything it calls, refuses the whole action. Nothing is saved, the player and the Game Master are
told that the rule couldn't be worked out and nothing has changed, and the private record names the
value. A value kept in one of the action's own `_` names counts once a step or a formula reads that
name, or another name the value has reached: one that nothing reads refuses nothing. In a record only
the field that failed counts; a list with one such item counts as a whole. A name given a good value
since, by any step, is good. A `{name}` with no value in a log line, a narration, a question or
an error's words is told but refuses nothing.

A character's creation rules can't declare it. A value they can't work out is null, and the character is
refused only if a `require` then fails. The player reads that requirement's own sentence, and the
refusal's diagnostic names the value in `actual`. When no `require` fails the character is made, and
nothing records the value.

A condition, a requirement or a cost that can't be worked out has always refused the whole action, in
every tool, because the engine can't know which way to go on.

Where a value may rightly be missing, say so with `value_or(value, otherwise)`: it gives `value`, or
`otherwise` when the value is null, was never set, or is under a key or position that isn't there.
`otherwise` is worked out only then. Any other mistake in `value` is still a mistake. For example, a
sailor's home port, when the ship's papers list one:

```yaml
set: {field: _home, value: "value_or(definitions.home_ports[actor_state.ship], null)"}
```

Where a rule keeps many of its names at once, to go on after a choice, and only some routes set them
all, one `unset_names: empty` on the step says so for every name its value reads by itself. A formula
in it that can't be worked out is still a mistake. Here a crossing keeps what it knows so far:

```yaml
set:
  field: _kept
  value: {ferry: _ferry, tide: _tide, passenger: _passenger}
  unset_names: empty
```

When a rule calls another, the called rule checks its own `parameters`, and its refusal goes back to the
Game Master. An input passed on whole, as `berth: '{port}'` or a field of an object input
(`berth: '{cargo.place}'`), keeps the action's own name on the way: the refusal says that `port` is
missing, not `berth`. That holds through every rule in between. A value the caller worked out has no such
name, so check the input it came from first, with a `reason` in the action's `pre_conditions`.

`collection_mechanics.v1` provides bounded pure value operations (`indices`, `portion`,
`joined`, `replaced`, `without`, `occurrences`, `one`, `ordered`, `text`, `total`),
exact multiset `partitions` and `completions`, and a `shuffle` effect. Searches consume
the shared execution budget. A shuffle samples a private order independent of public
action IDs, commits that order, and cannot precede a pending `request_choice` in the
same action. Retry and reopen use committed state rather than sampling again.

A `request_choice` that offers the player something inside an action that goes on either way, such as
"Spend a guard and lose only 1 health?" during an enemy's blow, declares the option that means "no":

```yaml
request_choice:
  choice_id: raise-guard
  prompt: Spend a guard and lose only 1 health?
  options:
  - id: guard
    label: Spend it
  - id: take
    label: Take the blow
  decline: take
```

`decline` names one of the listed option IDs. When the player sets the question aside, the action goes
on with that option. Without `decline`, a question set aside means the action that asked did not happen,
which is right for a question about the player's own action. Declare it wherever that would undo someone
else's.

Declare it too on every question asked after dice were rolled that has a "no", such as "Reroll?". A roll
the player has seen is never taken back, so without `decline` such a question can only be answered. With
it, a question set aside lets the roll stand.

`public_results.v1` supplies `publish: {fields: {...}}`. It selects the action's public
result context while nested mechanics may retain private calculations. Hidden shuffles
require explicit publication; raw temporary variables must not become results.

## Plan completion

The Plan definition and `BUILD CAMPAIGN PLAN` reference preserve FC-15 semantics.
Every objective linked to a finite act is required, and every condition within
each objective must be met by played facts. An authored alternative belongs inside
the condition it can satisfy. Include an observable closing event, such as the
named keeper receiving the survivors and responding to the rescue report.

Keep optional activities in side content or situations. They cannot replace the
main objective or add indefinite ending gates. Author concrete failure outcomes
and bounded immediate aftermath. The optional after-story follows the player's
Finish choice. Structurally valid text can still be vague; schema checks do not
replace the GM judgement and progression journeys.
