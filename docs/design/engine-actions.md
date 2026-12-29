# Engine actions: the engine works out what it can, and never accepts then fails

Design for [#291](https://github.com/pneuma-io/sylvia-gm/issues/291), with its four known
instances, [#276](https://github.com/pneuma-io/sylvia-gm/issues/276),
[#281](https://github.com/pneuma-io/sylvia-gm/issues/281),
[#325](https://github.com/pneuma-io/sylvia-gm/issues/325) and
[#326](https://github.com/pneuma-io/sylvia-gm/issues/326). The SRD Lite fixes
[#559](https://github.com/pneuma-io/sylvia-gm/issues/559),
[#194](https://github.com/pneuma-io/sylvia-gm/issues/194) and the package half of
[#284](https://github.com/pneuma-io/sylvia-gm/issues/284) ride on the same package version.
[#607](https://github.com/pneuma-io/sylvia-gm/issues/607) and
[#232](https://github.com/pneuma-io/sylvia-gm/issues/232) are part of this design. Daniel chose
on 3 Dec 2026 to ship the whole of #291 in 0.4.2.

The input-by-input inventory is in [engine-actions-inventory.md](engine-actions-inventory.md).

## 1. The promise

> No GM action is accepted and then fails later for a reason the engine could have checked at
> the start, and every pending state has an exit.

It goes under `play.take-action` in `docs/testing/feature-map.json`. Its checks are the
generated guarantee test (section 9, `owner-contract`) and the Ruleset build-time check
(section 8). The existing promise "Refusal does not secretly apply the rejected mechanical
effect" is linked there too.

Two rules follow from it:

1. **A call is a few game-level choices plus targets.** In a mapped scene, the engine works out
   distance, line of effect, sight, cover, area membership and recorded willingness from the
   saved state. The GM states a fact only when nothing saved can answer it.
2. **Accepting a call means it will resolve.** Every check the engine could make, it makes before
   anything is saved. A refusal names the input (`field_paths`) and the reason. Every pending
   state can be completed, abandoned or expired, with what was spent accounted for.

## 2. What is wrong today

These were measured on SRD Lite 0.3.29. The inventory has the full detail.

- **The GM supplies facts the engine already has.** The 184 public tools have 234 inputs that
  are scene facts, and many are required. `begin_srd_creature_attack` requires 16 inputs. Among
  them are the distance, whether each side can see the other, whether a fear source is in sight,
  the attack modifier, damage dice and ranges. The saved map and the prepared creature's stat
  block already hold all of these. The SRD Lite panels send fixed placeholders
  (`attack_distance: 0`, `actor_can_see_target: false`) because they have nothing better to
  send.
- **Some measurement exists, but only in places.** The package already has one scene-relation
  primitive, `resolve_srd_scene_relation_node`. It measures distance, plane, line of sight,
  sight (light, blindness, invisibility, blindsight, environments, illusions), hearing and
  cover. In 0.3.29 it reaches casts (`project_srd_lite_combat_recipient`), attacks and ten
  other paths. It does not reach every tool.
- **Accept-then-fail.** In combat, `begin_srd_spell_action` reserves the Action and opens a
  casting window, but the spell's own checks run only in `complete_srd_pending_action`. 0.3.29
  found 26 classes by hand and fixed most of them. The table in #291 lists what still fails only
  at completion. The other begin → complete pairs (attacks, extended casts, scene falls,
  after-hit Smites) were never swept.
- **Generic failure.** When the Ruleset hits an error that isn't a declared precondition,
  `authority/actions.rs::run_mechanic` commits `tool_execution_failed`, which names no input.
  #276 is the known case: walls without `occupies_cells` and `metadata` fail deep inside a
  `spatial_query`, and the GM gets "Check its declared inputs".
- **Untyped inputs.** `combat_scenes[]`, `guards_wards_corridors[]`, `guards_wards_stairs[]`,
  `plant_growth_exclusions[]` and `true_polymorph_body[].footprint` are bare
  `{"type": "object"}`, so the GM is never told their shape.

## 3. Words used here

- **Mapped scene:** the campaign has a saved spatial scene (SRD Lite:
  `lasting_state.spatial_scene`), in or out of combat.
- **Theatre of the mind:** no saved scene, or a fact about a body that has no position in it.
- **Input roles:** each model-visible input has exactly one:
  - **scene fact:** measured from the map in a mapped scene. The GM gives it only in theatre of
    the mind.
  - **recorded fact:** read from saved state (the character, a prepared creature, a recorded
    relationship). The GM gives it only when nothing is saved.
  - **choice:** who, what, where or which option. Always the caller's.
  - **GM ruling:** a fact about the fiction that Sylvia doesn't model, such as whether an object
    is flammable or what a Divination answer is. Always the GM's.
- **Pending state:** anything saved that waits for a later call. It might be a casting or attack
  window open for reactions, a saved movement, an Opportunity Attack trigger, a rest, an extended
  cast, or a mechanics choice waiting for a player.

## 4. Facts the engine works out

### 4.1 Declaring them

Two additions, both Ruleset-neutral. The host knows nothing about D&D.

**On an input**, a new schema key says which fact it is:

```json
"target_distance": {
  "type": "number", "minimum": 0,
  "x-sylvia-gm-fact": {"fact": "distance", "from": "caster_state", "to": "target"}
}
"targets_max_distance": {
  "type": "number",
  "x-sylvia-gm-fact": {"fact": "distance", "from": "caster_state", "to": "targets", "aggregate": "max"}
}
```

`aggregate` is `max`, `min`, `all`, `any` or `filter` (the list's members the fact holds for),
and applies when `to` names a list. A side may also name several inputs, of which a call gives
one: a spell's own origin among `environment_origin`, `sunburst_origin` and the rest (PR 3i). If
a call gives more than one of them, Sylvia doesn't pick: the fact isn't measured, the GM's value
stands, and `derived_facts` says so (`not_measured: ambiguous`, with the inputs given). `from` and `to`
name other inputs of the same call. The host strips the key from what the model sees, as it
already does for `x-sylvia-gm-derived`.

**In the runtime**, a new top-level section names the package's measuring tool and the facts it
answers:

```yaml
action_guarantees:
  format: 1
  facts:
    tool: measure_srd_action_facts   # private; runs in preflight mode
    supports: [distance, clear_path, sight, hearing, touch, reach, cover, same_plane,
               space_free, light, in_area, within_5_feet, witnesses, willing, ally,
               creature_type, attack_profile, components, hands]
  pending:                           # section 6; one entry per kind
    - kind: spell_cast
      collection: lasting_state.pending_srd_actions
      opened_by: [begin_srd_spell_action, begin_srd_after_hit_smite]
      complete: complete_srd_pending_action
      abandon: release_srd_unresolved_spell_cast
      lifetime: turn_bound
    - kind: extended_casting
      lifetime: spans_turns
      expires: [concentration_broken, other_action, turn_without_continue]
      at_fight_end: carries_on
      out_of_combat: continues
      # ...
```

`measure_srd_action_facts` is a thin package tool over `resolve_srd_scene_relation_node` and the
saved character and creature records. It runs under the existing deterministic preflight budget
(`preflight_only`: `set`, `require`, `call`, `condition`, `for_each`, `spatial_query`, ...), so
it can't write state or roll dice. For each request it answers with a value, or `null` when it
can't tell, together with a reason.

### 4.2 What the host does with a call

Before execution, in `authority/actions.rs`, before `validate_parameters` (so an omitted
required fact is measured, not refused) and `run_mechanic`
(`crate::action_guarantees::measure_facts`, PR 4):

1. It collects the call's fact inputs and asks the measuring tool once for all of them.
2. **The measured value wins.** If the GM also gave a value, Sylvia uses the measurement. The
   result's `derived_facts` lists every fact the engine supplied, and any GM value it overrode,
   so the narration can match the map (for example "measured 35 ft; you gave 30"). A refusal
   after measuring carries the same `derived_facts` (PR 3h), so a GM told "out of reach" sees the
   measured 30 ft that decided it. Each entry names its `source`: the measuring tool's word
   ("map", "record"), or "measured".
3. If a fact can't be worked out (no map, a body without a position, nothing recorded) and the
   tool needs it, the call is refused before execution. The refusal is
   `ruleset_precondition_failed`, with `field_paths: ["target_distance"]` and a reason saying
   why it's needed ("This scene has no map; give target_distance").
4. Fact inputs leave the model's `required` list. Their description gains one fixed sentence:
   "Sylvia measures this in a mapped scene; give it only in theatre of the mind." The tool list
   stays the same in every scene (no per-scene hiding, for the reasons in #117).

**The measuring tool's contract (PR 4).** The host runs it once per call with one input,
`requests`: a list of `{input, fact, from, to, aggregate}`, where `from` and `to` are the call's
values for the named inputs. It answers by publishing `facts` (`publish: {fields: {facts: ...}}`,
since spatial results are private otherwise): a list of `{input, value, reason}`, with `value`
null and a `reason` when it can't tell. Its writes are thrown away. A measuring tool that fails measures nothing, but never
silently (PR 3j): each fact it was asked for is listed in `derived_facts` as
`not_measured: measurement_failed` with the tool's reason, the GM's values stand, and a required fact the
GM didn't give is refused naming it.

### 4.3 The rules for each kind of scene

| Fact | During a fight, on its map | Outside a fight, or theatre of the mind |
|---|---|---|
| distance (and max over targets) | `resolve_srd_scene_relation_node`'s distance between the two saved bodies or points | GM gives it |
| line of effect, clear path | saved geometry: a blocking object or wall between them | GM gives it |
| sight | line of sight, then light at the target, blinded, invisible, blindsight, truesight, ethereal or blink plane, obscuring environments and illusions, all saved | GM gives it |
| hearing | same plane and no saved silence or deafness | GM gives it |
| touch, reach, within 5 ft | distance against the actor's reach (5 ft, or the weapon's or stat block's reach) | GM gives it |
| cover | the saved exposure (half at ≤ 0.5, three-quarters at ≤ 0.25, total with no line of effect) | GM gives it |
| in area | the area's shape at the chosen origin, queried against the saved bodies | GM gives it |
| same plane, space free, light at a point, support, fall height | the saved scene | GM gives it |
| witnesses | the scene bodies that can see the event, by the sight rule above | GM gives it |
| charmed by (`target_is_charmer`) | recorded (part E3): not Charmed, false; Charmed by a recorded effect from that creature (`timed_charm_caster_ids`), true; Charmed with no recorded charmer: GM gives it | same |
| mounted | recorded (part E3): the rider of a summoned steed (`otherworldly_steed_mount`, `phantom_steed_mount`), true. Any other mount isn't recorded: GM gives it | same |
| Medicine modifier | recorded (part E3): a prepared creature's saved `skill_check_modifiers`. A character's isn't saved: GM gives it | same |
| willing, whom to help, a chosen creature type | not facts: the call of whoever controls the creature (the player for a player character, otherwise the GM), or the caster's choice. `x-sylvia-gm-role: choice` | same |
| allies, hostility, attack profile, components, hands | not recorded completely enough to measure in 0.4.2; GM gives it (#747, below) | same |

A scene with some bodies placed and some not is handled one fact at a time. A fact that
involves an unplaced body is a theatre-of-the-mind fact.

**Only during a fight (part E2b4).** The map is the fight's: `start_combat_encounter_entities`
admits it and nothing keeps it current afterwards (`end_combat_encounter` leaves it saved). So the
measuring tool measures only while `combat.encounter_active` is true. Outside a fight it answers
"Outside a fight the map is not kept current; give it from the fiction", and the GM's value
stands, as the package's own out-of-combat rules already ask ("current fictional facts, never
... a cached map position"). The Combat map panel shows only during a fight too.

**Measure each input exactly as the package's own check of it measures (part E2).** Some tools
already check a GM's value against the map and refuse when it differs. For example, a created
creature's attack refuses an `attack_distance` that isn't its own measure of the gap between the
two spaces (`qualify_srd_created_actor_attack_geometry`), while `resolve_srd_scene_relation_node`
measures centre to centre. If the measuring tool used a different rule from the check, "the
measured value wins" would trip the package's own refusal. So before an input gets its
`x-sylvia-gm-fact`, every place the package checks or reads it is surveyed. The measuring tool
answers that fact the same way, and scenarios cover the hits and ranges a measured value
decides.

**Distances on a grid count squares; areas are shapes (part E2b, #736).** SRD 5.2.1 counts a
diagonal square on a grid as 5 ft. So every creature-to-creature distance on a battle map (reach,
touch, "within N ft", spell range, a sense's range) is the largest per-axis gap between the two
spaces, in whole grid squares (`measure_srd_grid_distance`): a diagonal neighbour is 5 ft, two
diagonal squares are 10 ft. An area's radius (a sphere, a cylinder, a barrier) is not a
distance between two creatures but a shape at a point, so it stays a straight-line measure from
the area's origin. The package's own checks and the measuring tool use the same rule for each,
so a measured fact still matches every check of it.

**Inputs that stay rulings in 0.4.2 (part E2b3), and why.** Each still asks the GM; issue #747
(milestone 0.5) measures them after a per-family survey; the survey and its decisions are in
[Map facts and map casting](map-facts-and-map-casting.md).

| Inputs | Why the GM still gives it |
| --- | --- |
| `origin_distance`, `origin_has_clear_path`, `caster_can_see_origin` | A shared input whose point is each spell's own origin input (`environment_origin`, `sunburst_origin`, ...). In combat each spell family measures its own origin and overrides the GM's value (Mass Cure Wounds: footprint distance, `srd_information_barriers`, `resolve_srd_illumination_point_sight`). Point sight aborts on a point with no lit zone, so measuring it needs a safe pre-check first. |
| `summon_distance`, `summon_space_unoccupied`, `caster_can_see_summon_space`, `created_actor_distance`, `created_actor_clear_path`, `created_actor_space_unoccupied`, `created_actor_space_visible` | In no spell's argument contract; the summoning families check the space themselves when they place the creature. |
| `created_actor_lighting`, `hound_lighting`, `illusion_lighting`, `information_lighting`, `mansion_lighting`, `phantom_steed_lighting`, `rope_trick_lighting` | Light at a point, which needs the same zone-lighting pre-check as point sight. |
| `all_targets_in_area` | Membership of the spell's own area, whose shape and size depend on the spell, which the facts tool isn't given. |
| `mage_hand_*`, `minor_same_plane` | Mage Hand and the minor-utility cantrips; Light's and Mending's contracts allow 15 origin inputs each, which part F narrows first. |
| `cast_srd_reaction_spell`'s facts | Its caster isn't the active creature, so "a missing side is the active creature" would be wrong. A later step could measure from its named caster. |
| `resolve_srd_sight`'s `distance`, `lighting`, `obstruction` | A query tool whose inputs are the GM's description of what is being looked at. |

**Facts from records (part E3).** The measuring tool also reads saved state, with
`"source": "record"`, during a fight or not, since records stay current. A record fact gives a
value only where the saved state settles it; otherwise the GM's value stands. Of the 173 inputs
the classifier called "record", 16 are measured (`target_is_charmer` on nine attack tools,
`mounted` on five, `medicine_modifier` on two). 44 are the caller's choice: the five willingness
inputs, `ally_state`, `mask_creature_type`, `created_creature_type`, and `unbound_d20_test`'s
`ability_modifier` and `proficiency_bonus`. The rest stay rulings in 0.4.2 and are on #747:

| Inputs | Why the GM still gives it |
| --- | --- |
| A creature's stat-block attack: `attack_modifier`, `damage_expression`, `damage_modifier`, `damage_dice_count`, `damage_die_size`, `normal_range`, `long_range`, `attack_uses_weapon` | `prepare_srd_creature` doesn't save attack profiles; saving them is a 0.5 design. |
| `verbal_component_available`, `somatic_component_available`, `material_component_available`, `spellbook_readable` | Gagging, room to gesture and reaching a component aren't modelled; magical Silence is a map fact for later. |
| `attack_ability`, `other_wielded_weapons`, `wielding_two_handed`, `hand_free` | An active weapon set already decides them; without one, the finesse choice is the attacker's. |
| `calm_allies`, `caster_allies`, `fighting_caster_targets`, `enemy_states`, `close_enemy_incapacitated` | Allegiance isn't recorded, and recorded hostility (`fighting_actor_ids`) covers only creatures that have already fought each other, not "you or your allies". |
| `sleepless_targets` | Sleep immunity comes from traits that aren't saved uniformly. |
| `source_save_dc` | Condition sources don't store their DC. |
| `npc_modifier` | `resolve_srd_sight` uses it for a Perception check or an illusion's saving throw, depending on `test`; a fact can't see which. |
| `base_passive_perception` | `read_srd_passive_perception` re-derives and uses the saved base itself; a fact measured before the call could only report an older copy. |
| `target_is_charmer` on `resolve_opportunity_attack` and `resolve_unarmed_opportunity_attack` | The reacting creature comes from the pending reaction, not an input, so a fact has no side to read. |

## 5. No accept-then-fail

### 5.1 The completion dry run

Each pending kind declares the tool that completes it (section 6). When a call opens a pending
state, before anything is saved, the host dry-runs that completion and accepts the call only if
the dry run succeeds:

1. The opener runs as today, in memory, on a `MemoryStateBridge`.
2. If its outcome opened a declared pending kind, the host clones the bridge and the dice
   stream, then runs the completion tool (for example
   `complete_srd_pending_action(pending_action_id)`) against the clone. The clone and the cloned
   rolls are thrown away, so the real roll stream and recordings don't move.
3. If the completion refuses, the opener is refused with the completion's reason and
   `field_paths`, and nothing is saved.
4. If the completion succeeds, or stops to ask a player a mechanics choice, the opener commits.

The dry run draws every roll from its own seeded stream, even when a scripted or recorded source
is installed for the process (the Ruleset test worker, the comparison sessions), so the rolls that
source gives the real calls don't move (PR 3e). Resolve-first at a boundary uses the real dice,
since its results are committed.

The dry run applies to turn-bound kinds only (PR 3d): a state that spans turns completes later,
by its own rule, so its completion would refuse right after it opens (an extended cast whose time
hasn't passed).

This is the "begin-time dry run of the completion validator" that #291 proposes. Because the
host runs the completion itself, it covers every pending kind, including any added later, with
nothing copied by hand. It also covers the two walls that 0.3.29 couldn't check early, because
their validators write state: those writes now land on the thrown-away clone. The begin-time
checks 0.3.29 added by hand stay; they just become redundant.

Some outcomes after acceptance are legitimate rather than failures. A Counterspell, a Shield, a
failed save or a target that moves during the window all happen through the rules, and the
dry run assumes no reaction is taken. The guarantee test checks this distinction.

The host side is `crates/sylvia-app/src/action_guarantees.rs`. It runs the completion with
`PackageMechanic::run`, the same mechanic, state copies and dice as an ordinary call. The run's seed
adds a salt naming it, so the ordinary call's dice and every recording stay as they are. A
completion that fails as a Ruleset defect fails the opener the same way, with the dry run named
in the admin audit's cause, so it is never accepted first.

### 5.2 What it costs

An opener now runs its completion twice: once dry, once for real. That happens only for
openers: casts and attacks in combat, extended casts, falls and Smites. Both runs share the
existing per-call budget, so a heavy spell can't run away.

## 6. Every pending state has an exit

`action_guarantees.pending` lists each kind with its exits and what each exit accounts for.
Every kind is marked with one of two **lifetimes**, and the build-time check (section 8)
requires the mark:

- **turn-bound: resolves first.** The action belongs to the current turn and is waiting only on
  its reaction window. **Decided by Daniel (5 Dec 2026):** when the GM ends the turn or the
  fight while one is unresolved, the engine resolves it first, as if completed, innermost first.
  The turn-end or fight-end result carries each resolved action's card. A cast or attack the GM
  started is never silently lost, and ending a turn is never blocked by a window the GM forgot.
  The section 5 dry run means that resolution can't be refused for a checkable reason.
- **spans turns: <its expiry>.** The state is meant to last across turns. Turn end never
  completes it. It ends by its own rule, and the row says what happens at fight end and out of
  combat.

Abandoning is still the GM's explicit choice, through the release tools.

| Pending kind (saved where) | Opened by | Complete | Abandon (GM) | Lifetime | At fight end | Out of combat |
|---|---|---|---|---|---|---|
| spell cast window (`pending_srd_actions`, `spell_cast`) | `begin_srd_spell_action`, `begin_srd_after_hit_smite` | `complete_srd_pending_action` | `release_srd_unresolved_spell_cast`: Action used, no slot spent | turn-bound: resolves first | resolves first | not opened: casts resolve directly (`cast_spell_outside_combat`) |
| spell attack window (`spell_attack`: Produce Flame, Chromatic Orb and its leap, Scorching Ray, Vampiric Touch) | the cast's completion | `complete_srd_pending_action`, `choose_srd_chromatic_orb_leap` | release: Action used, no slot spent | turn-bound: resolves first | resolves first | not opened |
| character, creature or unarmed attack window (`character_attack`, `creature_attack`, `unarmed_strike`), including after-hit riders | `begin_srd_character_attack`, `begin_srd_creature_attack` | `complete_srd_pending_action` | new `release_srd_pending_action`: the attack is spent and doesn't hit | turn-bound: resolves first | resolves first | not opened |
| received-damage reaction window (`received_damage`) | damage that offers a Reaction | `complete_srd_pending_action` | release: no Reaction spent | turn-bound: resolves first | resolves first | not opened |
| scene fall (`scene_fall`) | `begin_srd_scene_fall` | `complete_srd_pending_action` | none: a fall always lands | turn-bound: resolves first | resolves first | resolves at once |
| mounted balance (`otherworldly_mount_balance`) | a mounted creature knocked or moved | `resolve_srd_otherworldly_mount_balance`, then complete | none: the save decides | turn-bound: resolves first | resolves first | resolves at once |
| extended casting (`extended_casting`: a cast longer than one action) | `begin_srd_extended_spell_action`, `begin_srd_spell_cast` | `continue_srd_extended_spell_action`, `continue_srd_spell_cast` each turn, until the casting time has passed | release: the spell fails, no slot spent | spans turns: the caster takes the Magic action on each turn. The cast fails, with no slot spent, if Concentration breaks, the caster takes a different action, or a turn passes without continuing (the existing `interrupt_srd_extended_casting` paths) | carries on: the remaining time passes in rounds out of combat | continues with `elapsed_rounds` |
| Freezing Sphere held globe (a timed source, not a window) | completing Freezing Sphere and keeping the globe | thrown or slung: a normal resolution at the point of impact | set down: it stays where it was put, still timed | spans turns: if it hasn't shattered after 1 minute, it explodes where it is (`explode_srd_freezing_sphere_globe`) | carries on; still timed | the timer runs with `advance_srd_lasting_time` |
| Teleport journey (`teleport_resolution`, held inside the cast) | a paid Teleport cast | each step resolves through the cast's continuation (destination facts, then the mishap table) until arrival | none: the slot is paid and the travellers are in transit | spans steps, not turns: in the rules it's instantaneous. Each step needs the GM's destination facts, so turn end leaves it open and blocks nothing else | left open; the travellers are gone from the fight | continues the same way |
| saved movement (`pending_srd_movement`) | `move_srd_scene_creature` | `complete_srd_coordinate_movement(continue_movement: true)` | `continue_movement: false`: movement so far stands | turn-bound: at turn end it stops where it is | stops where it is | the exploration round's budget applies |
| Opportunity Attack trigger (`pending_reaction`) | `trigger_opportunity_attack`, movement | `resolve_opportunity_attack`, `resolve_unarmed_opportunity_attack` | `take_reaction: false` | turn-bound: cleared at turn advance, as today | cleared | not opened |
| forced Reaction retreat (`reaction_retreat`, #326) | a failed Dissonant Whispers save on the map in combat | `begin_srd_reaction_retreat`, the move, then `finish_srd_reaction_retreat` | none: the spell compels it; with no route away, `route_ended: true` | turn-bound: resolves first, the move ending where it is | released | not opened: the card tells the GM to narrate it |
| controlled steed phase | `begin_srd_controlled_steed_phase` | `pause_srd_controlled_steed_phase` | the same | turn-bound: paused at turn end, as today | paused | not opened |
| rest | `begin_srd_rest` | `complete_srd_rest` | interrupted rest (existing rules) | spans turns: no combat turns pass during a rest; starting a fight interrupts it | not reachable: a rest can't run during a fight | completes or is interrupted |
| mechanics choice for a player | any tool that asks | the player's answer | `cancel` where the choice allows it | turn-bound: the answer comes before the turn can end; turn end asks it first | asked first | asked first |

Today `advance_srd_lasting_time` and the turn-advance paths refuse with "Complete the pending
reaction window before advancing its turn or time". For turn-bound kinds, those guards change to
"resolve first, then advance". For kinds that span turns, the guard no longer waits on them.

This table is the first pass. The declaration step (PR 6, part E) checks each row against the
runtime, and the build-time check then keeps it complete.

**How a runtime declares it (PR 3b).**
- `boundaries: {turn_end: [...], fight_end: [...]}` names the tools that end a turn and a fight.
  `turn_start: [{tool, holder}]` names the tools that begin one and the input whose turn it is,
  where the engine refreshes per-turn resources (docs/reference/content-formats.md, "Turn starts").
  Before one runs, the host resolves each open state the boundary resolves, by its boundary
  exit, last opened first. It ends each state a fight end expires by its abandon exit. A state
  that can't resolve any more is ended by its abandon exit; one with no abandon exit refuses the
  boundary with its reason, and one that would need a player's choice refuses it too. The
  boundary call's result lists each resolution (`resolved_first`, with its card).
- **Step by step.** An action can take several calls of its exit: a hit saves its roll and waits
  for the target's Reaction before its damage. The host repeats the exit until the state is
  closed. An exit that leaves its state open and unchanged is a Ruleset defect.
- **One roll.** A boundary call that is refused saves nothing, the actions it resolved included.
  Those resolutions draw their dice from the open action, the step and the campaign's saved
  revision, not from the call. A refused call leaves the revision as it was, so ending the turn
  again gives the unfinished action the same roll; whatever is saved in between moves it, so the
  same action left open in a later round or fight rolls anew.
- **As many steps as it takes.** Each open state may take 64 steps at one boundary, counted apart
  from the others. SRD Lite's longest action takes 11: Scorching Ray with a level 9 slot, ten hits.
- **Resolve after (PR 3g).** A boundary call can itself open a turn-bound state: SRD Lite's
  `end_combat_turn` hands off an Earthquake fissure, a Telekinesis release or a Mirage support
  loss as a `scene_fall`. The host resolves each such state in the same call, by the same exit,
  last opened first, so the next turn starts with nothing of the old one open. The result lists
  them in `resolved_after`. One that needs a player's choice (Feather Fall) or whose exit refuses
  can't refuse the boundary, since it didn't exist before the call. It stays open, and the result
  names it in `left_open` (`kind`, `id`, `exit`, `reason`); the package's own guards then ask for
  it before anything else.
- A kind's `collection` is a path from a state root, `state.` or `combat.`. Its open entries are a
  mapping's values keyed by their ids, or, with `id_field`, the one object held there, its id in
  that field (`reaction_retreat`).
- `resolve` names the boundary exit when it isn't `complete`, for a state completed over several
  calls.
- `open_when: {field, equals}` counts an entry as open only while that field holds that value
  (PR 3c). SRD Lite keeps finished windows in `pending_srd_actions` with `status: completed`,
  `lost` or `ineligible` until its stack empties, so its kinds declare
  `open_when: {field: status, equals: open}`.

## 7. Precise refusals

- **Typed schemas.** Every input that is a bare object today gets a full schema:
  - `combat_scenes[]` describes the scene: `map`, `geometry`, `entities`, `zones` and `terrain`,
    with each shape's required keys (`crates/sylvia-engine/src/spatial/scene.rs`'s closed sets).
    The two keys GMs leave out, `occupies_cells` (default `true`, the spatial engine's own
    default, since a wall fills its cells) and `metadata` (default `{}`, for geometry and
    zones), become optional, and the package fills them before the scene reaches
    `spatial_query`.
  - The Guards and Wards, Plant Growth and True Polymorph shapes get the same treatment.
  - `validate_parameters` then refuses a malformed scene before initiative, with the path and
    the missing or extra keys (`mechanics_validation_failed`, `validation.field_paths`, for
    example `combat_scenes[0].geometry[0].volume`). Part A's scenario covers it.
- **The spatial closed-schema message stays as it is.** With typed scenes the host refuses a
  malformed scene first, so `spatial_query` meets one only through a Ruleset defect. Changing
  the engine's message would also change the frozen-Python parity vectors.
- **Field paths for engine-side input errors.** When a spatial or other effect fails on a value
  that came straight from an input, the host maps it to that input's `field_paths`. This is done case by case in PR 7, where the guarantee test finds
  such a failure; typed inputs (part A) already give most refusals their path.
- **`tool_execution_failed` remains only for genuine Ruleset defects.** These are recorded in
  the admin audit as now. The guarantee test fails on any `tool_execution_failed` it reaches
  from schema-valid input, so each one becomes a package fix with a precondition.
- **Refusal text names the real shape.** #325's "Cone creature proxy" also reaches spheres; the
  area collectors name their own shape.

## 8. The build-time check

The check has two halves, one per place the rules live.

**The runtime half** is `crates/sylvia-engine/src/ruleset/action_guarantees.rs` (PR 3).
`ruleset/schema_validator.rs` calls it with one line whenever a Ruleset runtime is validated:
package install, Builder publish, and `cargo xtask srd-lite check`. It fails the Ruleset when
`action_guarantees`:
- is malformed, or names a tool the runtime doesn't have;
- names a completion or abandon exit whose `id_parameter` isn't a parameter of that tool;
- declares a kind more than once;
- has a `collection` that isn't a path from `state.` or `combat.`, an `id_field` that isn't an
  identifier, an `open_when` without an identifier field and a text value, a `resolve` exit that
  isn't a valid exit, or `boundaries` that name a tool the runtime doesn't have;
- has a kind that lacks a completion, an abandon exit (or `abandon: null` with a
  `no_abandon_reason`), or its lifetime mark. The mark is `turn_bound` (resolved first at turn
  and fight end), or `spans_turns` with its `expires` rules, `at_fight_end` (`carries_on`,
  `resolves_first`, `expires` or `left_open`) and `out_of_combat` (`continues`,
  `resolves_at_once` or `not_opened`).

`cargo xtask srd-lite check` also fails when SRD Lite's runtime has no `action_guarantees` section
at all (part E), so a later edit can't silently switch the host's guarantees off.

The section is optional. A Ruleset that declares it opts in to the host's guarantees.

**The package half** belongs with package admission (PR 4), because tool input schemas live in
the package record, which the engine never sees. It fails a package whose Ruleset declares
`action_guarantees` when:
1. a model-visible input of a public tool has no role (`x-sylvia-gm-fact`, or `x-sylvia-gm-role`
   `choice` or `ruling`). The inventory is generated from these annotations.
2. a fact input names a fact the measuring tool doesn't list in `supports`, a `from`/`to` that
   isn't an input of the same tool, or an `aggregate` other than `max`, `min`, `all`, `any` or
   `filter` (PR 3j).
3. an exit tool of a pending kind isn't a public tool.
4. a model-visible input is a bare `{"type": "object"}` or an array of them.

**`package_problems` is the gate for package tool schemas** (`crates/sylvia-app/src/action_guarantees.rs`,
run at package admission and by `cargo xtask srd-lite record`). The domain's
`validate_json_schema`, with its `x-sylvia-gm-fact` shape check, validates participant and
state schemas only; package admission never runs it on tool input schemas. So a rule for a
tool's facts or roles belongs in `package_problems`, and a test of it goes through
`package_problems`, never only through the domain check. (Part E2b2's `filter` aggregate passed
admission while the domain check still refused it; PR 3i aligned the two.)

**Undeclared openers are caught at runtime, not statically.** The first plan was a static walk:
a public tool whose call closure writes a declared pending collection must be a declared opener.
In SRD Lite about 99 public tools write `pending_srd_actions`, mostly to update or clear entries,
so a static walk can't tell opening from updating. Instead, the host compares the collection
before and after each call to find a new entry for the section 5 dry run. A new entry whose kind
isn't declared, or which a tool opens without being declared as its opener, is a gap: the call
still runs, and its outcome carries an `action_guarantee_gap` consequence. The guarantee test
(section 9) calls every action tool and fails on any gap, so it finds every one.

Whether a completion itself succeeds is checked at runtime, by the section 5 dry run on every
call, not proved statically. The build-time check makes sure every opener has a completion to
dry-run.

## 9. The guarantee test over every action tool

`crates/sylvia-owner/tests/action_guarantee.rs`, check kind `owner-contract`. It runs generated
calls against the real owner and SQLite, and compares them with a small model of the promise.
It lives with the owner's tests because it builds its campaigns with the Builder's scenario
preparation (`sylvia-agent`), which `sylvia-app` can't depend on.

- **Fixtures**, each built once and copied for every case. The bundled Rift Awakening bard and
  an SRD wolf prepared with its scores:
  - in a mapped fight, the wolf 30 ft away, the bard's turn begun;
  - the same with the wolf 300 ft away;
  - on the same map after the fight ended (mapped exploration);
  - with no map and no fight (theatre of the mind). SRD Lite starts every fight on a map, so
    theatre of the mind is out of combat;
  - in the mapped fight on the wolf's turn, so creature tools act (SRD Lite 0.3.32);
  - in a mapped group fight of the bard and two wolves, the bard's turn begun (SRD Lite 0.3.32).
- **Generated calls, for every public tool in the package record**, built from its schema:
  - choices only, with every fact omitted, in the mapped fight, in mapped exploration, on the
    wolf's turn and in the group fight;
  - with facts that contradict the map, in the same two;
  - with the target out of range (the far fight);
  - with random schema-valid values: every model-visible input, optional ones and facts
    included, any integer in range, and an id nothing is saved under, in the mapped fight and
    on the wolf's turn;
  - in theatre of the mind, with each needed fact missing.

  The 117 implemented spells run through all five shapes as `begin_srd_spell_action`,
  `cast_spell` and `cast_spell_outside_combat` calls. That extends 0.3.29's four-shape spell
  sweep to every action tool.
- **The model** knows only the promise and the Ruleset's own `action_guarantees` declarations,
  not the rules. It checks that:
  1. a refusal leaves the campaign revision unchanged, has a refusal code and a reason, is never
     `tool_execution_failed`, and lists in its field paths every input its reason blames
     (`input 'NAME'`);
  2. an accepted call leaves no `action_guarantee_gap` and no failed execution, and a choice it
     asks takes an answer;
  3. every pending state an accepted call opened can be completed, and abandoned where its kind
     has an abandon exit: the test replays the calls up to the opener, calls the exit with the
     state's id, and the state must be gone;
  4. after any sequence, ending the turn and ending the fight succeed (or say no fight is
     running) and leave no declared pending state open. Every SRD Lite kind is turn-bound, so
     none is left to span turns;
  5. a refused call saved nothing (the existing "Refusal does not secretly apply the rejected
     mechanical effect" promise).
- **Deterministic.** Each tool's calls come from its own seeded stream, so a run of some tools
  repeats the full run's calls. `SYLVIA_ACTION_GUARANTEE_CASES` sets the calls per tool and shape
  (2 by default) for long runs on boat.dev, `SYLVIA_ACTION_GUARANTEE_TOOLS` limits the tools,
  `SYLVIA_ACTION_GUARANTEE_SHARD=i/n` takes a share of them, `SYLVIA_ACTION_GUARANTEE_JOBS` sets
  how many run at once, and `SYLVIA_ACTION_GUARANTEE_VERBOSE` prints every call. `cargo test`
  skips the sweep; `docs/rust-port/check.sh` runs it as `action-guarantee-1` to `-3`.
- **Minimized regressions.** A failing case shrinks: first steps, then optional inputs, then
  values. The test prints the smallest case as a `REGRESSION` line. Once the failure is fixed,
  the case goes in `crates/sylvia-owner/tests/vectors/action_guarantee_regressions.json`, and
  `saved_regressions_keep_the_promise` replays every saved case on every `cargo test`.
- It's Rust, so it needs no Python. It replaces the 0.3.29 Python sweep (removed with #622),
  which no longer runs.
- **Engine-side input errors** (section 7) the test reaches become refusals in the host
  (`input_refusal` in `crates/sylvia-app/src/authority/actions.rs`): a state-bound input the
  campaign has no saved value for; a spatial query refusing a value at `$.<input>` the call
  gave, or at a path inside the one input that holds it (`combat_scenes[0].map.id`); and a saved mapping without the key an input named. Each names its input in
  `field_paths`. Anything else stays a defect.

## 10. The related issues

- **#276 (walls):** section 7. The schema, the defaults and the named keys.
- **#325 (Sleep):** a character's creature type is their species' type (section 4.3), so the
  area collectors stop refusing whenever a ready-party character is on the map. The collector
  also skips bodies outside the area before checking type, and its refusal names the real
  shape.
- **#326 (Dissonant Whispers):** on a failed save, the target spends its Reaction, if it has
  one, and moves as far from the caster as its Speed allows by the safest route.
  - **Owed:** on a map in combat the failed save records `state.reaction_retreat` (stage
    `owed`). A target with no Reaction, an Incapacitated one, or one with Speed 0 owes none; the
    card says why, and the damage still applies.
  - **Run by the GM:** `begin_srd_reaction_retreat` lends the interrupted turn to the target,
    saving its budget the way the Otherworldly Steed phase does. The target gets its own Speed,
    no action, and `combat.phase` `reaction_retreat` (so the automatic monster-turn finish and
    the action tools don't apply). The GM moves it with the ordinary `move_srd_scene_creature`,
    so Opportunity Attacks follow the usual coordinate movement windows.
    `finish_srd_reaction_retreat` checks that the target used its whole Speed (or the safest
    route ended, `route_ended`) and ended farther from the caster, unless it dropped, then
    restores the interrupted turn.
  - **Comes first:** while a retreat is owed, ordinary actions are refused through the
    pending-window guard, and `end_combat_turn` is refused. `end_combat_encounter` releases it.
    Section 6 declares it turn-bound; its resolve-first fallback ends the move where it is.
  - **Without a map**, or outside combat, the card says the target must use its Reaction to move
    away, and the GM narrates it.
  - **Found on the way, #695:** no character ever had the Opportunity Attack Reaction (only
    `prepare_srd_creature` granted it). A character now counts as having it.
- **#281 (Bardic Inspiration):** a new public tool, `use_srd_bardic_inspiration`. The bard spends
  a use (and a Bonus Action in combat) and picks another creature within 60 ft who can see or
  hear them (facts given as inputs until part E annotates them). It gets the die (d6; d8, d10,
  d12 from bard level 5, 10, 15, the level read from the bard's classes) for one hour (600
  rounds), one die at a time.
  - When the holder fails a D20 Test (`d20_test`, so ability checks, attack rolls and saves alike),
    a character is asked through the existing mechanics choice whether to roll it. Any other
    creature rolls it by itself when the die could turn the failure into a success: a GM input
    would have to reach every tool that makes a D20 Test, and none needs one for this. A natural
    1 on an attack roll can't be saved.
  - The Character panel stops showing a resource whose maximum is 0, such as **Second Wind** on
    a bard.
- **#607 (the party's own spells):** the SRD Lite combat surface replaces its three fixed cast
  actions with one templated cast action. The owner (`authority/direct_actions.rs`) binds `spell`
  and `slot_resource` from the selection. It accepts only spells the acting character can cast
  with a slot they have, from the same castable-spell list the GM's tool list uses, and the panel
  source carries that list per actor. The frontend half (one button per castable spell) goes to
  whoever then owns the panel code (lane A has finished; batch B1, or this item).
- **#232 (exposure by state string):** a spell id counts only where state records a spell. That
  means a `spell`, `spell_id` or `source_spell` field, or an entry under a declared active-effects
  path, not any free-text string. Before narrowing, the change checks every SRD Lite lasting
  effect for the field it stores its spell under, so no follow-up tool disappears.
- **#559, #284 (package cards), #194:**
  - the Scene movement card's distances say feet;
  - Creature Prepared shows the creature's name, not its state id;
  - Time Passed shows minutes or hours, not rounds;
  - Slow and Secret Chest compute their saved values instead of storing expression text.

## 11. What the model sees, and the package version

### 11.1 One SRD Lite version: 0.3.30

All package changes ship as one version, 0.3.30, merged after lanes B, C and E. A bump
re-pins the content hash in 71 files (18 Plans, `app-data`, about 50 test-vector files in five
crates) and changes 45 of the 82 comparison recordings on each platform, so it's done once.

### 11.2 `cargo xtask srd-lite`, built first

The Python scripts that regenerated `package-record.json` left with #622. `cargo xtask srd-lite`
replaces them (PR 2; usage in `xtask/README.md`):

- **`record`** regenerates both SRD records (files, sizes, hashes, `content_sha256`) through the
  package materializer, as `update_srd_lite_spell_repairs.py` did.
- **`tools NAME...`** rebuilds a public tool's `input_schema` from its runtime parameters, keeping
  the authored keys, as `_tool_schema` did.
- **`version X.Y.Z`** sets the version and runs `record`.
- **`rebind`** rebinds the bundled Lite Plans to the current SRD Lite through the Builder's
  snapshot path, as `refresh_public_lite_plans.py` did, then re-pins the ready campaigns and the
  Builder's worked examples. A Plan whose owned Setting is behind its sources (its authored
  Character Files, or a Rift party template archetype with no weapon chosen or encounter
  creature without a size) is rebuilt with those files updated.
- **`check`** (run by `check-release source`) fails on stale records, stale Plans or examples,
  tool-schema drift from the runtime, and argument contracts naming unknown inputs.

On unchanged main, `record` reproduces both records byte for byte, and `check` passes and writes
nothing.

**Two things are out of scope.**
- The inventory moves to PR 7, since it has nothing to read until part E annotates the inputs.
- The spell argument-contract analysis (`srd_lite_argument_contracts.py`, an abstract interpreter)
  isn't ported. Contracts only change if a spell's inputs change; part E either keeps them
  unchanged or ports the analysis.

**What a rehearsal showed.** A trial 0.3.30 bump (`version`, then `rebind`) in a scratch tree
rebound 17 Plans. Then about 40 test files in `sylvia-domain`, `sylvia-app`, `sylvia-agent` and
`sylvia-owner` failed.
- They replay frozen Python records and read the shipped SRD Lite, Plans and Setting as their
  input, so a new package changes their expected outcome.
- Swapping hashes in the vectors is wrong: much of that data stands for saved 0.4.1 campaigns,
  and some hashes are computed from the data's own content.
- #630 gave the comparison sessions a reviewed re-record procedure, but not these vectors.

So, before part G, the bump needs **a re-record mode for the behaviour vectors that read shipped
content**. It is a small switch: the test writes Rust's output in place of the recorded one, and
the PR shows the vector diff for review, exactly as for sessions. That is PR 2b in section 12.

### 11.3 Saved campaigns can take the update

`authority/campaign_rules_update.rs::tool_input_change` treats almost any schema change as
"explicit adaptation required". That would leave every saved 0.4.1 campaign on 0.3.29 with all
these bugs. The reviewed-compatible classes grow to cover what this design changes:

- the new annotation keys (`x-sylvia-gm-fact`, `x-sylvia-gm-role`), as model guidance;
- an input leaving `required` (`relaxed_required_inputs`);
- a new optional input (`added_optional_inputs`);
- a bare object input, or a list of them, gaining a schema (`typed_object_inputs`).

The preview's notice adds "Actions describe their inputs more fully, and some can be left for
Sylvia to work out." (PR 4; `differences.md` row VP6, since Python reported these as
incompatible.)

Typing an object is a narrowing, but every value it now refuses was already failing at
execution. New tools (Bardic Inspiration, the general release tool) are additions, which are
already allowed. The rules-update preview lists the new class. Saved pending actions keep their
parameters; their state schema is unchanged.

**A real-save test proves it** (part G, which owns the bump):
- It starts from a 0.4.1-shaped saved campaign on SRD Lite 0.3.29, stopped mid-fight with a spell
  cast window open, made with 0.4.1's own data shapes.
- The campaign takes the 0.3.30 rules update through the normal preview and adopt commands.
- The open window then completes correctly, and in a second copy is released correctly, with
  the accounting in section 6.
- Ending that turn resolves the window first.

### 11.4 Frozen replays and re-recordings

- `package_mechanic_runs.rs` replays Python's 0.3.29 records against the shipped runtime, which
  it finds by hash. It gets a frozen, gzipped 0.3.29 runtime (about 1.8 MB) so those replays
  keep checking the engine port, not the new package.
- Tool schemas, refusal texts and results change what the model sees. Each affected session is
  re-recorded under the #630 procedure (`docs/rust-port/comparison-tool.md`, "Re-recording a
  session"): record from the Rust owner, `diff` against the old recording, and explain every
  changed line in the PR.
- The package bump checklist applies too: Builder examples, README and
  `docs/launch-compatibility.md` versions, the architecture contract's SRD Lite section,
  `npm ci` where browser tests need it, and one "What's changed" line for the release notes,
  sent to the coordinator.

## 12. Pull requests

Ownership follows `review.md` section 8. Engine, domain, agent and app code waits for lane E's
PR for that crate to merge (#635, then #628 per crate). xtask is shared.

| # | PR | Closes | Waits for | Changes recordings |
|---|---|---|---|---|
| 1 | **Design and inventory** (docs only, this branch) | none | none | no |
| 2 | **`cargo xtask srd-lite`**: record, tools, version, rebind, check; byte-for-byte on main | none | lane E #635 (the one-word `pub fn srd_source_drafts`) | no |
| 2b | **Re-record mode for the behaviour vectors that read shipped content** (about 40 test files in domain, app, agent and owner), with the reviewed-diff procedure written into `docs/rust-port/comparison-tool.md` | none | lanes C and E's #628 for those crates | no (the mode is off by default) |
| 3a | **The runtime half of the build-time check** (section 8): the `action_guarantees` runtime section, typed for the host and checked at Ruleset load | none | lane E #635, #628 (engine) | no (SRD Lite declares nothing yet) |
| 3b | **Host guarantees framework**: the completion dry run (a state copy from the opener's result, its own dice), the runtime check for undeclared openers, the resolve-before-turn-end hook; the section's `boundaries`, `id_field` and `resolve`. Tested on a small synthetic runtime. Field-path mapping for engine-side input errors moves to PR 7, case by case where the guarantee test finds one; part A made spatial key names unnecessary | none | #628 (app) | no (SRD Lite declares nothing yet) |
| 4 | **Host facts**: `x-sylvia-gm-fact` and `x-sylvia-gm-role` admission; fill before execution; `derived_facts`; model description; rules-update classes. Synthetic tests | none | #628 (domain, agent, app) | no |
| 5 | **Host #607 and #232**: templated panel cast action binding; spell exposure by declared fields | none (the package half comes in 6) | #628 (agent, app) | possibly #232 sessions; explained in the PR |
| 6 | **SRD Lite 0.3.30**, one bump, built as a stack on an integration branch, reviewed part by part (below) | #276 #281 #325 #326 #559 #194 #284 | 2, 2b, 3–5, lanes B, C, E | yes: one re-record |
| 7 | **Guarantee test**, regressions, feature-map promise, inventory now generated | **#291** | 6 | no |

PR 6's parts, each a reviewable PR into `engine-actions/srd-lite-0.3.30`:

- **A:** #276 typed scenes and defaults.
- **B:** #325.
- **C:** #326.
- **D:** #281 and the Second Wind row.
- **E:** every input annotated; the measuring tool; pending declarations; resolve-before-turn-end.
- **F:** #559, #194, the #284 cards, the #607 cast action, the other typed objects.
- **G:** the bump. That's:
  - `xtask srd-lite version 0.3.30` and `rebind`;
  - the behaviour vectors re-recorded with PR 2b's mode, with their diffs explained;
  - the frozen 0.3.29 replay runtime, next to `package_mechanic_runs.rs` as test data;
  - the real-save rules-update test (section 11.3);
  - Builder examples and versioned docs;
  - re-recordings with the diff summary;
  - the release-notes line.

The integration branch stays rebased on main and merges into main as one PR soon after part G.
That PR carries the "Closes" lines, since they only work on the default branch.

#607's frontend half (one cast button per spell the actor can cast) is part of this item. It goes
in PR 5, or in part F if it needs the package half, after batch B1's first PR merges.

Before each PR is reported:
- **PRs 2–5, 7, part G and the final PR into main:** `docs/rust-port/check.sh` on Windows, plus
  the complete Linux run on boat.dev (up to 4 plain sandboxes, `scripts/setup_linux_dev.sh`).
- **Parts A–F:** Windows `check.sh`, plus the Linux parts they affect.

Every sandbox is deleted afterwards, and no cloud CI is used.

**Live check before the final merge.** These are real-model fights in Rift Awakening on both
providers (the coordinator arranges accounts and the driving rules), covering:

- a fight started in a walled yard;
- Sleep with the party on the map;
- Dissonant Whispers moving its target;
- Bardic Inspiration granted and used;
- creature and character attacks and an Opportunity Attack with no facts given;
- a cast left open at turn end, which resolves;
- the GM's refusal count per fight, against the 0.4.1 re-run traces.

## 13. Risks

- **The bump's reach.** The Plans, ready campaigns and Builder examples, about 40 vector files,
  and 45 recordings per platform. `xtask srd-lite rebind`, PR 2b's vector re-record and a single
  session re-record keep this to one pass. The vector and recording diffs are the review
  surface.
- **The measuring tool in preflight mode.** If `resolve_srd_scene_relation_node` reaches a
  handler outside the preflight set (for example, `log`), the measuring tool needs a
  preflight-safe path. PR 6 part E finds out first.
- **Measured-wins changes outcomes the GM narrated around.** `derived_facts` in the result is
  how the GM sees what the map said.
- **Cost.** One extra completion run per opener. The live check records turn timings against
  0.4.1.
