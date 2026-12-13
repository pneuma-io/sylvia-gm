# The map answers the rest, and spells cast from the map (#747, #828)

Design for [#747](https://github.com/pneuma-io/sylvia-gm/issues/747) (SRD Lite measures the
remaining point, area and summon facts) and
[#828](https://github.com/pneuma-io/sylvia-gm/issues/828) (area, multi-target, object and self
spells cast from the combat map panel). It builds on [Engine actions](engine-actions.md)
(#291), whose rules it keeps: facts are measured only during a fight, the measured value wins,
and each input is measured exactly as the package's own check of it measures.

Measured on main `a97de8c7`, SRD Lite 0.3.32.

## 1. What a player gets

- **In a fight, the GM no longer says where a spell's point is relative to the caster, whether
  it can be seen or reached, how it is lit, or who is inside an area.** The map already knows,
  so a Fireball that the GM described as catching three goblins catches the creatures that are
  actually in its sphere, and a Thunderwave can't hit a wolf 30 ft away.
- **The party casts every spell the panel can bind from the Combat map**, not only single-target
  ones: pick a point for Fireball or Sleep, aim Burning Hands, tick up to three creatures for
  Bless, touch an object for Light, or just press Shield of Faith on yourself. The GM narrates
  the result as it does now.
- **After a fight, nothing treats the fight's map as the present.** Outside a fight, the GM gives
  these facts from the story, as the package already asks.

## 2. What is wrong today

Found by a walk of the runtime (`rulesets/srd-lite/runtime/ruleset.yaml`) and confirmed by
scenario probes through the owner.

1. **Some area spells take the GM's word for who is inside.** In a fight, Acid Splash, Burning
   Hands, Circle of Death, Fireball, Lightning Bolt, Flame Strike, Fire Storm, Ice Storm,
   Sunburst, Sleep, Fear and Mass Cure Wounds compute their area from the map. **Thunderwave,
   Cone of Cold, Shatter, Freezing Sphere, Vitriolic Sphere, Meteor Swarm, Ice Knife's burst and
   Chain Lightning's extra bolts** don't: their family checks each listed creature's saving-throw
   state, never its place. A Thunderwave listing a wolf 30 ft away begins in a fight; Shatter,
   Freezing Sphere, Vitriolic Sphere and Meteor Swarm have no point input at all, only the GM's
   `origin_distance` and target list.
2. **Self-centred areas ask for a distance of zero.** Thunderwave and Cone of Cold refuse
   "Missing required parameter 'origin_distance'" unless the GM writes `origin_distance: 0`.
3. **The GM is still shown, and sometimes asked for, facts the family measures itself.** Every
   cast tool lists `origin_distance`, `origin_has_clear_path`, the `created_actor_*` facts and the
   Mage Hand facts for every spell (they are in the argument contracts' `common` set), all as
   `ruling`. Where the family measures in a fight, the GM's value is ignored or compared and
   refused when it differs (Ice Storm refuses a supplied creature list that contradicts the map),
   so the GM is asked for work that can only be wrong.
4. **Some point facts are trusted in a fight.** Thaumaturgy's sensory effects
   (`origin_distance`, `origin_has_clear_path`, `minor_same_plane`), Arcane Eye's
   `information_lighting`, a created creature's `created_actor_lighting` (written onto its new
   body as its light) and Sunburst's `caster_can_see_origin` (which lets a blocked point through
   when false).
5. **Dead inputs.** No Lite family reads `summon_distance`, `summon_space_unoccupied`,
   `caster_can_see_summon_space`, `hound_lighting`, `illusion_lighting`, `mansion_lighting`,
   `phantom_steed_lighting` or `rope_trick_lighting`: they are passed along and dropped.
   `all_targets_in_area` is read only by Calm Emotions, which isn't in the Lite catalogue. The GM
   is still shown all nine.
6. **The fight's map is read as current after the fight.** A static walk finds 138 public tools
   whose calls reach `spatial_scene` with no fight check on the way (#747's audit). And a new
   fight on the same map keeps each returning creature's old position over the one the GM gives
   (`admit_srd_lite_combat_scene` only adds rows whose id is new).

## 3. The survey: every point input in the Lite catalogue

"In a fight" is what the family does when a fight is running on the map; "Fact" is what this
design measures it as (section 4). Distances are grid squares, the #736 rule: from the
nearest square of the caster's space to the point (`measure_srd_point_grid_distance`). Clear
path is `srd_information_barriers` with the `solid` rule from that nearest point. Sight at a point
is `resolve_srd_illumination_point_sight`, light at a point is the containing zone's ambient
light through `resolve_srd_information_light`.

| Input | Read by (Lite spells) | Measured to | In a fight today | Fact |
|---|---|---|---|---|
| `origin_distance` | Area save damage at a point: Acid Splash, Circle of Death, Fireball (`environment_origin`); Sunburst (`sunburst_origin`); Fire Storm (`fire_storm_cubes`); Shatter, Freezing Sphere, Vitriolic Sphere (none) | the spell's point | measured, except Shatter, Freezing Sphere, Vitriolic Sphere (GM's) | measured by the family for all (4.1); `point_distance` to the spell's origin |
| | Self areas: Burning Hands, Lightning Bolt, Thunderwave, Cone of Cold | none (0) | 0 for Burning Hands and Lightning Bolt; GM must give 0 for the others | 0 from the family (4.1) |
| | Composite: Flame Strike, Ice Storm (`environment_origin`), Meteor Swarm (none) | the point | measured, except Meteor Swarm | measured by the family; Meteor Swarm gains its points (4.1) |
| | Chain Lightning | the primary target | GM's | `distance` to `target` (already measured as `target_distance`) |
| | Mass Cure Wounds (`environment_origin`) | the point | measured (`qualify_srd_lite_mass_cure_sphere`) | `point_distance` |
| | Thaumaturgy (`minor_point`) | the point | GM's | `point_distance` |
| | Dispel Magic on a Light (`recovery_source_id`) | the light's object | measured (`dispel_srd65_illumination_selection`) | `distance` to the object |
| `origin_has_clear_path` | Mass Cure Wounds, Thaumaturgy, Dispel Magic on a Light | as above | measured, except Thaumaturgy | `point_clear_path` |
| `caster_can_see_origin` | Mass Cure Wounds, Sunburst | the point | measured for Mass Cure; Sunburst lets a blocked point through when the GM says false | `point_sight`; Sunburst reads the measured value |
| `created_actor_distance`, `created_actor_clear_path`, `created_actor_space_unoccupied`, `created_actor_space_visible` | Find Steed, Guardian of Faith, Summon Dragon (`created_actor_position`) | the creature's space | measured by `create_srd_source_actor_scene` (grid distance, barriers, point sight, a placement query) | `point_distance`, `point_clear_path`, `point_sight`, `space_free` |
| `created_actor_lighting` | the same three | the creature's space | GM's, written to the new body | `point_light` |
| `information_lighting` | Arcane Eye (`information_position`) | the eye's point | GM's | `point_light` |
| `minor_same_plane` | Thaumaturgy (`minor_point`, `minor_object_id`) | the point or object | GM's | `same_plane` (point or body) |
| `mage_hand_caster_distance`, `mage_hand_move_distance`, `mage_hand_clear_path`, `mage_hand_object_contact`, `mage_hand_placement` | `control_srd_mage_hand` (the hand made by Mage Hand) | the hand and its new point | distances measured by the control tool on the map; the rest GM's | `point_distance` from the hand's body; `point_clear_path`; contact and placement stay the GM's choice (they describe what the hand does) |
| `all_targets_in_area` | none in Lite (Calm Emotions only) | | | hidden (4.4) |
| `summon_distance`, `summon_space_unoccupied`, `caster_can_see_summon_space` | none | | | hidden (4.4) |
| `hound_lighting`, `illusion_lighting`, `mansion_lighting`, `phantom_steed_lighting`, `rope_trick_lighting` | none in Lite | | | hidden (4.4) |

Each origin fact's `to` lists every origin input it can be measured to, of which a call gives
one (PR 3i of #291). The catalogue test checks each Lite spell's contract against that list
(section 6).

## 4. The design

### 4.1 Every area spell finds its own creatures in a fight

The families that already measure keep doing so. The ones that don't are brought onto the same
collectors, so in a fight the creatures inside come from the map, never the GM's list:

- **Thunderwave** (15-ft cube from the caster) and **Cone of Cold** (60-ft cone) through
  `collect_srd_cone_creature_targets`, as Burning Hands is: an aim direction
  (`instant_area_direction`) and the caster as apex. Their origin distance is 0.
- **Shatter, Freezing Sphere, Vitriolic Sphere** through `collect_srd_sunburst_creature_targets`,
  as Fireball is. Their contracts gain `environment_origin`, the point a player or the GM picks.
- **Meteor Swarm** gains `meteor_swarm_points` (four points) and collects each 40-ft sphere, a
  creature in several counted once, as the spell says.
- **Ice Knife's burst** (5 ft around the target) and **Chain Lightning's extra bolts** (each
  within 30 ft of the primary target) measure from the target's space.

A GM `targets` list given for one of these in a fight is ignored, and the result says which
creatures were inside, as the five measured spells do now. Outside a fight they keep their
current behaviour (the GM says who is inside).

### 4.2 New facts in `measure_srd_action_facts`

The facts tool gains facts between a creature and a **point** (an `[x, y, z]` input) or an
object, each built on the helper the family uses:

| Fact | Measures | Built on |
|---|---|---|
| `point_distance` | grid distance from the `from` body to the point | `measure_srd_point_grid_distance` |
| `point_clear_path` | no solid barrier from the body's nearest point to the point | `srd_information_barriers` (`solid`) |
| `point_sight` | the body can see the point | `resolve_srd_illumination_point_sight` |
| `point_light` | the light at the point (`bright`, `dim`, `darkness`, `magical_darkness`) | the containing zone's ambient light, `resolve_srd_information_light` |
| `space_free` | a creature of the spell's size fits at the point | the `placement` query `create_srd_source_actor_scene` runs |
| `same_plane` | (extended) a point on the body's plane, or an object's plane | the bodies' `metadata.plane` |

`resolve_srd_illumination_point_sight` refuses (and would fail the whole facts call) for a point
outside the map or in no lit zone. The facts tool checks both first, as #291's E2b3 note asked,
and answers `null` with a reason instead ("The point is outside the map", "No zone lights this
point; give it from the fiction").

`space_free` needs the creature's size, which depends on the spell. **The host change:** a fact
may name inputs to pass along, `"with": ["spell", "created_actor_height"]`, which reach the facts
tool as `with: {name: value}`. It's Ruleset-neutral, admitted by the same shape check and
`package_problems` (a `with` input must be an input of the tool). Nothing else changes in the
host; the measured value still wins and is listed in `derived_facts`.

### 4.3 Annotations

Each surveyed input gets its `x-sylvia-gm-fact` with `from: caster_state` and `to` the list of
origin inputs from the survey (for example `origin_distance`: `point_distance` to
`[environment_origin, sunburst_origin, minor_point]`). Measured inputs leave `required`, and the
model sees the fixed sentence "Sylvia measures this in a mapped scene; give it only in theatre of
the mind." `cast_srd_reaction_spell`'s facts are measured from its named caster
(`from: caster_state`), which is what #291 left for later.

### 4.4 Dead inputs are hidden

The nine unread inputs get `x-sylvia-gm-model-hidden: true` and leave the argument contracts'
`common` sets. Both are reviewed-compatible rules-update changes
(`campaign_rules_update.rs::tool_input_change`), so saved campaigns can take the update; removing
the inputs outright would not be.

### 4.5 The fight's map after the fight

`end_combat_encounter` keeps the map (walls, zones, objects and their records, which
exploration spells use), but its **creature bodies stop being positions**: each creature body is
marked `off_map` (kept for its records, skipped by every lookup of a creature's place). Then:

- every tool that reads a creature's place outside a fight finds none and asks the GM, as the
  package's out-of-combat rules already say ("current fictional facts, never a cached map
  position");
- a new fight places each returning creature where the GM's `combat_scenes` says, not where it
  stood last time.

The audit then checks the 138 tools against this one rule rather than one by one: a run of the
guarantee test's generated calls in **mapped exploration** (the same map after the fight) is
compared with the same calls after moving every creature body. Any tool whose result changes
still reads a stale place; each is fixed or named in the PR. Objects keep their places: nothing
moves them between fights except the spells that record their moves.

### 4.6 The harder groups from #747's comments

| Group | Decision | Why |
|---|---|---|
| Point, area, summon, light, plane (this table's section 3) | **Now** | Measurement of the saved map. |
| `fear_source_in_sight` (15 tools; the panel sends `false`) | **Now**, for recorded sources | Fear and the timed sources record their source (`timed_condition_frightened`); sight from the Frightened creature to any recorded source is measured. Frightened from `apply_srd_condition` records none ("unowned"), so the GM's value stands there, as for `target_is_charmer`. |
| Routes: `safe_route`, `blocked_route`, `shortest_route`, `route_blocked`, `flee_distance`, `visible_fear_casters` (Fear's turn, Command's Flee and Approach) | **Now** | The engine has path queries (`path`, `circle_route`) and the movement code already uses them. |
| `outside_enemy_line_of_sight`, `heavily_obscured` (Hide) | `heavily_obscured` **now** (obscuring zones at the hider); `outside_enemy_line_of_sight` with allegiance below | Obscurement is on the map; "enemy" is not recorded. |
| Opportunity-attack sight (`trigger_opportunity_attack`, `prepare_srd_coordinate_opportunity`) | **Now** | The mover is in the pending movement (`pending_srd_movement`); a `mover` side reads it. |
| `cast_srd_reaction_spell`'s facts | **Now** | From its named caster (4.3). |
| Terrain and plane: `difficult_terrain`, `current_plane`, `dismount_ground_supported` | **Now** | Difficult-terrain zones, a body's plane and the ground under a point are on the map. |
| `end_in_air`, `jump_distance` | Stay the caller's choice | They say what the mover does (land or stay aloft, how far to jump), not a fact. |
| The steed's `established_*` and `mount_*` | Stay as they are | Outside a fight they are fictional by design; in a fight the steed tools check the bodies themselves. |
| `resolve_srd_sight`'s `distance`, `lighting`, `obstruction` | Stay rulings | A query about something the GM describes, not a saved body. |
| Allies and hostility: `enemy_within_5_feet`, `close_enemy_can_see_caster`, `calm_allies`, `caster_allies`, `fighting_caster_targets`, `enemy_states`, `close_enemy_incapacitated`, `outside_enemy_line_of_sight` | **Follow-up issue**: record who is on whose side | Not a measurement: Sylvia records no allegiance, and recorded hostility covers only creatures that have fought each other. What counts as "your allies" is a product decision (party and companions? charmed creatures? summons?) for Daniel, with its own saved record and panel. |
| A creature's stat-block attack (21 inputs) | **Follow-up issue**: save prepared creatures' attacks | A new record of `prepare_srd_creature` (attack names, bonuses, damage, ranges, reach) and the creature panel that shows it; the map plays no part. |
| Components and the spellbook (36) | **Follow-up issue**: model gagging, bound hands and Silence | Nothing records them yet. Magical Silence could be a zone fact once its zone is on the map. |
| Weapon hands (24) | Stay | An active weapon set already decides them; without one, finesse is the attacker's choice. |
| `sleepless_targets` | **Follow-up issue** with the trait record | Sleep immunity comes from traits that aren't saved uniformly. |
| `source_save_dc` | **Now** | Store the DC on the timed condition source when it's installed (Fear, the control spells); read it back. |
| `npc_modifier`, `base_passive_perception`, `target_is_charmer` on the two opportunity-attack resolvers | Stay | #291's reasons hold: the value depends on the call's mode, is re-derived by the tool itself, or has no side to read. |

## 5. Casting from the map (#828)

### 5.1 The castable list says each spell's shape

`record_srd_castable_spells` lists every prepared spell the panel can bind, not only
single-target ones. Each entry gains `shape`:

| Shape | The player picks | The cast binds | Spells (examples) |
|---|---|---|---|
| `target` | one creature | `target` | Sacred Flame, Guiding Bolt, Healing Word |
| `targets` | up to `max_targets` creatures (from the spell and slot) | `targets` | Bless, Bane, Command, Hold Person, Magic Missile's darts |
| `point` | a point within range | the spell's point (`environment_origin`, `sunburst_origin`, ...) | Fireball, Sleep, Shatter, Fog Cloud, Misty Step |
| `aim` | a direction from the caster | `instant_area_direction` (apex the caster) | Burning Hands, Thunderwave, Cone of Cold, Lightning Bolt, Fear |
| `point_targets` | a point, then up to N creatures in its area | point and `targets` | Mass Cure Wounds |
| `self` | nothing | the caster only | Shield of Faith on yourself, False Life, Blur |
| `object` | an object on the map | the spell's object input | Light, Mending |

A spell that also needs a choice the panel can't make (Command's word, Polymorph's form, a damage
type) isn't listed, so the GM still casts it in the story. `x-sylvia-gm-castable-spells`, the
host's projection and `cast_choice_valid` carry `shape` and `max_targets` through; a list from an
older package without `shape` reads as `target`, so saved lists keep working.

### 5.2 The palette

One cast button per listed spell, as now. Choosing it shows the picker its shape needs, using the
coordinate map's existing selections (`aim_point`, `area`, `orientation`) and one new one: a
**creature list**, ticked on the map up to the spell's limit, with a count ("2 of 3"). The
preview draws the area the engine will use (the owner's `_lite_pending_area_shapes`), so what the
player sees before committing is the area that resolves.

### 5.3 The owner checks the choice

The owner (`authority/direct_actions.rs`) checks the shape the way it checks one target now: the
spell is on the actor's list with that shape, a `targets` choice names distinct creatures on the
map, no more than `max_targets`, and a point is inside the map. Everything else (range, sight,
area membership) is the engine's, through the same cast as the GM's. A refusal shows on the
panel as now.

### 5.4 Effects

The Effects lane (#917) draws spell effects over the same map from the committed cast: its
targets and the area shape the engine recorded. This lane adds no drawing of its own beyond the
picker's preview; the two lanes agree the file regions in `tactical-map.js` before either edits
it.

## 6. Tests

- **Scenarios** (`srd_lite_scenarios.rs`, through the owner): each spell family's point facts
  measured and winning over a contradicting GM value; a point outside the map or unlit answering
  `null`; Thunderwave and Shatter finding the creatures actually inside; a creature placed by a
  new fight where the GM says.
- **The catalogue test**, extended as #291 promised: for every fact whose side lists several
  inputs, each Lite spell's argument contract allows exactly one of them where the spell's
  family reads the fact, and at most one otherwise.
- **The guarantee test** (`action_guarantee.rs`): every action tool still keeps the promise; the
  mapped-exploration differential run of 4.5 is a new shape in it.
- **Panel**: a host test of `cast_choice_valid` for each shape; browser tests of the pickers.

## 7. Pull requests

1. This design (docs only).
2. Host: the fact `with` inputs (4.2), admission and `package_problems`. Synthetic tests.
3. **SRD Lite 0.3.33** (#747): 4.1–4.6, the catalogue test, the re-seed and re-record. One bump,
   in the recording slot, after the Effects lane's bump if theirs is ready first.
4. Host and panel (#828): shape-aware `castable_spells`, owner validation, the creature-list
   selection and the pickers.
5. **SRD Lite 0.3.34** (#828): `record_srd_castable_spells` lists every bindable spell with its
   shape; panel cast actions per shape.
6. Follow-up issues opened for the four groups in 4.6.

Each code PR runs the complete check on boat.dev and the affected Windows parts, including
`srd-scenarios-*` and `action-guarantee-*`.
