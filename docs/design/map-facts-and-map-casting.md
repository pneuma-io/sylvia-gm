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
- **The party casts from the Combat map 106 of the 117 Lite spells**, not only single-target
  ones: pick a point for Fireball or Sleep, aim Burning Hands, tick up to three creatures for
  Bless, split Magic Missile's darts, choose Command's word, touch an object for Light, or just
  press False Life. The 11 left are reactions, a smite cast with a hit, castings of a minute or
  more, and spells whose choice is free text (5.1). The GM narrates the result as it does now.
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

As built in the first Spatial SRD Lite bump:

- Thunderwave's cube is the Lightning Bolt prism with its height set to the cube's 15 ft.
- Meteor Swarm's points are a new choice input, `meteor_swarm_points`, which a fight requires.
  A creature's Cover is the least it has from any point whose sphere holds it, since one
  exposed blast is enough.
- Ice Knife's burst is every creature whose space is within 5 ft of the target's by the grid
  rule, the target included, and the map's list replaces the GM's.
- Chain Lightning's leaps stay the caster's choice, as the spell says; the map checks each one
  is within 30 ft of the first target and refuses the cast if not.
- Ice Knife was refused on the caster's last slot of its level (#948); the same bump fixes it.

A GM `targets` list given for one of these in a fight is ignored, and the result says which
creatures were inside, as the five measured spells do now.

Outside a fight, in theatre of the mind, they keep their current behaviour: the GM says who is
inside. The same holds in **mapped exploration** (the map kept after a fight): once 4.5 takes the
creature bodies off the map, there is nothing current to measure, so the GM's list is used for
these eight as for the area spells that measure today, and the result says the list came from
the GM's account of the scene, not the map.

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
| `point_same_plane` | a point is on the body's plane | the planes of the zones containing the point |

`point_same_plane` was first drawn as an extension of `same_plane`; it became its own fact so the
facts tool needn't test what kind of thing `to` names.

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
| `outside_enemy_line_of_sight`, `heavily_obscured` (Hide) | `heavily_obscured` **now** (obscuring zones at the hider); `outside_enemy_line_of_sight` with sides (#926) | Obscurement is on the map; "enemy" needs the recorded sides. |
| Opportunity-attack sight (`trigger_opportunity_attack`, `prepare_srd_coordinate_opportunity`) | **Now** | The mover is in the pending movement (`pending_srd_movement`); a `mover` side reads it. |
| `cast_srd_reaction_spell`'s facts | **Now** | From its named caster (4.3). |
| Terrain and plane: `difficult_terrain`, `current_plane`, `dismount_ground_supported` | **Now** | Difficult-terrain zones, a body's plane and the ground under a point are on the map. |
| `end_in_air`, `jump_distance` | Stay the caller's choice | They say what the mover does (land or stay aloft, how far to jump), not a fact. |
| The steed's `established_*` and `mount_*` | Stay as they are | Outside a fight they are fictional by design; in a fight the steed tools check the bodies themselves. |
| `resolve_srd_sight`'s `distance`, `lighting`, `obstruction` | Stay rulings | A query about something the GM describes, not a saved body. |
| Allies and hostility: `enemy_within_5_feet`, `close_enemy_can_see_caster`, `calm_allies`, `caster_allies`, `fighting_caster_targets`, `enemy_states`, `close_enemy_incapacitated`, `outside_enemy_line_of_sight` | **0.5, #926**: record each creature's side in a fight | Needs a new record first: Sylvia records no sides, and recorded hostility covers only creatures that have fought each other. The GM assigns a side when placing a creature (`combat_scenes`); the party's characters, companions and summons are on the party's side by default; a tool changes a side mid-fight; being Charmed doesn't change it by itself. Tokens show their side without relying on colour. #926 has its own short design note. |
| A creature's stat-block attack (21 inputs) | **0.5, #927**: save prepared creatures' attacks | Needs a new record of `prepare_srd_creature` (attack names, bonuses, damage, ranges, reach) and the creature panel that shows it; the map plays no part. |
| Components and the spellbook (36) | **0.5, #928**: record gagging, free hands, focuses and Silence | Nothing records them yet. Magical Silence becomes a zone fact at the caster's place. |
| Weapon hands (24) | Stay | An active weapon set already decides them; without one, finesse is the attacker's choice. |
| `sleepless_targets` | **0.5, #929**: record condition immunities from traits | Sleep immunity comes from traits that aren't saved in one form yet. |
| `source_save_dc` | **Now** | Store the DC on the timed condition source when it's installed (Fear, the control spells); read it back. |
| `npc_modifier`, `base_passive_perception`, `target_is_charmer` on the two opportunity-attack resolvers | Stay | #291's reasons hold: the value depends on the call's mode, is re-derived by the tool itself, or has no side to read. |

The four issues (#926 to #929) are 0.5 work, not later work. This lane picks them up after #828
unless another worker is free first.

## 5. Casting from the map (#828)

### 5.1 The castable list says each spell's shape

`record_srd_castable_spells` lists every prepared spell the panel can cast, not only
single-target ones. Each entry gains `shape`, its pick limits per slot, and any extra choices:

| Shape | The player picks | The cast binds |
|---|---|---|
| `target` | one creature | `target` |
| `target` or `object` | one creature or one object | `target` or the spell's object input |
| `targets` | distinct creatures, up to the limit for the chosen slot | `targets` |
| `targets`, repeats | a count per creature, totalling at most the spell's darts, rays or beams | `projectile_targets` or `attack_targets` (the package already allows repeats there) |
| `point` | a point | the spell's point input (`environment_origin`, `sunburst_origin`, `created_actor_position`, ...) |
| `points` | several points (Fire Storm's cubes, Meteor Swarm's four) | `fire_storm_cubes`, Meteor Swarm's new points input (4.1) |
| `aim` | a direction from the caster | `instant_area_direction`, with the caster as apex |
| `point_targets` | a point, then up to the limit of creatures in its area | the point and `targets` |
| `wall` | a point and an orientation | the wall's origin and axis inputs |
| `self` | nothing | the caster |
| `object` | an object on the map | the spell's object input |

**Extra choices.** Where a spell needs a choice from a closed list in its contract (a damage
type, Command's word, a condition, a skill, an ability), the entry lists the options and the
panel offers them beside the picker. Where the contract types the choice as free text but the
spell's options are a closed list (Greater Restoration's effect, Alter Self's option,
Thaumaturgy's effect), 0.3.34 narrows the input to an enum, which is a reviewed-compatible rules
update. A choice is left to the GM only when it is genuinely open: free text, or a form chosen
from outside the package.

Weapons for Shillelagh and True Strike come from the caster's wielded weapons, which are
recorded.

`x-sylvia-gm-castable-spells`, the host's projection and `cast_choice_valid` carry the new fields.
A list from an older package without `shape` reads as `target`, so saved lists keep working.

**Every Lite spell.** Of the 117 spells in the Lite catalogue, 106 are cast from the panel. A
spell shows only when it is prepared and the caster can cast it this turn.

| Spell | Shape | Choice beside the picker | Picks |
|---|---|---|---|
| Acid Arrow | `target` |  |  |
| Acid Splash | `point` |  |  |
| Aid | `targets` |  | 3, +1 per slot above 2 |
| Alter Self | `self` | option: Aquatic Adaptation or Natural Weapons; Change Appearance stays with the GM (free description) |  |
| Arcane Eye | `point` |  |  |
| Aura of Life | `self` |  |  |
| Bane | `targets` |  | 3, +1 per slot above 1 |
| Beacon of Hope | `targets` |  | any number |
| Befuddlement | `target` |  |  |
| Bless | `targets` |  | 3, +1 per slot above 1 |
| Blight | `target` |  |  |
| Blindness/Deafness | `targets` | Blinded or Deafened, per creature | 1, +1 per slot above 2 |
| Blur | `self` |  |  |
| Burning Hands | `aim` |  |  |
| Chain Lightning | `targets` |  | the first is the primary target; 3 more within 30 ft of it, +1 per slot above 6 |
| Charm Monster | `targets` |  | 1, +1 per slot above 4 |
| Chill Touch | `target` |  |  |
| Chromatic Orb | `target` | damage type: acid, cold, fire, lightning, poison or thunder |  |
| Circle of Death | `point` |  |  |
| Cloud of Daggers | `point` |  |  |
| Command | `targets` | word: Approach, Drop, Flee, Grovel or Halt | 1, +1 per slot above 1 |
| Cone of Cold | `aim` |  |  |
| Cure Wounds | `target` |  |  |
| Darkvision | `target` |  |  |
| Daylight | `point` or `object` |  |  |
| Death Ward | `target` |  |  |
| Disintegrate | `target` or `object` | an object is a Wall of Force or Resilient Sphere on the map |  |
| Dispel Magic | `target` or `object` | a magical effect with no token on the map stays with the GM |  |
| Dissonant Whispers | `target` |  |  |
| Dragon’s Breath | `target` | damage type: acid, cold, fire, lightning or poison |  |
| Eldritch Blast | `targets`, repeats |  | beams by caster level: 1, 2 at 5, 3 at 11, 4 at 17 |
| Enhance Ability | `targets` | ability per creature: Strength, Dexterity, Intelligence, Wisdom or Charisma | 1, +1 per slot above 2 |
| Etherealness | `self` |  | at slot 8 or 9 also up to 3 willing creatures per slot above 7 (`targets`, the caster included) |
| False Life | `self` |  |  |
| Fear | `aim` |  |  |
| Find Steed | `point` | creature type: Celestial, Fey or Fiend |  |
| Finger of Death | `target` |  |  |
| Fire Bolt | `target` or `object` |  |  |
| Fire Shield | `self` | warm or chill |  |
| Fire Storm | `points` |  | up to ten 10-ft cubes, each touching another |
| Fireball | `point` |  |  |
| Flame Strike | `point` |  |  |
| Fly | `targets` |  | 1, +1 per slot above 3 |
| Fog Cloud | `point` |  |  |
| Freedom of Movement | `targets` |  | 1, +1 per slot above 4 |
| Freezing Sphere | `point` |  |  |
| Greater Restoration | `target` | what it ends, from the spell's list |  |
| Guardian of Faith | `point` |  |  |
| Guidance | `target` | skill |  |
| Guiding Bolt | `target` |  |  |
| Harm | `target` |  |  |
| Heal | `target` |  |  |
| Healing Word | `target` |  |  |
| Hex | `target` | ability |  |
| Hold Monster | `targets` |  | 1, +1 per slot above 5 |
| Hold Person | `targets` |  | 1, +1 per slot above 2 |
| Hunter’s Mark | `target` |  |  |
| Ice Knife | `target` |  |  |
| Ice Storm | `point` |  |  |
| Inflict Wounds | `target` |  |  |
| Insect Plague | `point` |  |  |
| Lesser Restoration | `target` | condition: Blinded, Deafened, Paralyzed or Poisoned |  |
| Light | `object` |  |  |
| Lightning Bolt | `aim` |  |  |
| Longstrider | `targets` |  | 1, +1 per slot above 1 |
| Mage Armor | `target` |  |  |
| Mage Hand | `point` |  |  |
| Magic Missile | `targets`, repeats |  | 3, +1 per slot above 1 (darts) |
| Mass Cure Wounds | `point_targets` |  | up to 6 in the 30-ft sphere |
| Mass Healing Word | `targets` |  | up to 6 |
| Meteor Swarm | `points` |  | four points |
| Misty Step | `point` |  |  |
| Poison Spray | `target` |  |  |
| Power Word Heal | `target` |  |  |
| Power Word Kill | `target` |  |  |
| Power Word Stun | `target` |  |  |
| Protection from Energy | `target` | damage type: acid, cold, fire, lightning or thunder |  |
| Protection from Evil and Good | `target` |  |  |
| Ray of Frost | `target` |  |  |
| Ray of Sickness | `target` |  |  |
| Revivify | `target` | a creature that died in the last minute |  |
| Sacred Flame | `target` |  |  |
| Scorching Ray | `targets`, repeats |  | 3, +1 per slot above 2 (rays) |
| Shatter | `point` |  |  |
| Shield of Faith | `target` |  |  |
| Shillelagh | `self` | the club or quarterstaff, from the caster's wielded weapons |  |
| Shocking Grasp | `target` |  |  |
| Sleep | `point` |  |  |
| Sleet Storm | `point` |  |  |
| Spare the Dying | `target` |  |  |
| Speak with Animals | `self` |  |  |
| Starry Wisp | `target` |  |  |
| Stinking Cloud | `point` |  |  |
| Stoneskin | `target` |  |  |
| Summon Dragon | `point` |  |  |
| Sunburst | `point` |  |  |
| Thaumaturgy | `point` or `object` | the effect, from the spell's list; one that needs free text (a sound, a description) stays with the GM |  |
| Thunderwave | `aim` |  |  |
| Tree Stride | `self` |  |  |
| True Strike | `target` | the weapon, from the caster's wielded weapons; weapon or radiant damage |  |
| Vicious Mockery | `target` |  |  |
| Vitriolic Sphere | `point` |  |  |
| Wall of Fire | `wall` | line or ring; which side burns |  |
| Wall of Stone | `wall` |  |  |
| Web | `point` | on the floor or filling the cube |  |
| Zone of Truth | `point` |  |  |

The other 11 aren't offered from the palette:

| Spell | Why the panel doesn't offer it |
|---|---|
| Commune | 1-minute casting; the questions are free text |
| Contact Other Plane | 1-minute casting; the questions are free text |
| Counterspell | a reaction, cast when its trigger happens rather than on the caster's turn; the reaction prompt is outside #828 |
| Divine Smite | cast as part of a hit, so it belongs with the attack's result rather than the palette |
| Foresight | 1-minute casting |
| Geas | 1-minute casting; the command is free text |
| Legend Lore | 10-minute casting; the subject is free text |
| Mending | 1-minute casting |
| Polymorph | the beast form is a stat block from outside the package's prepared creatures |
| Shield | a reaction, cast when its trigger happens rather than on the caster's turn; the reaction prompt is outside #828 |
| Suggestion | the suggested course of action is free text |

### 5.2 Slot level

The slot comes first, from the slots the entry lists (the existing `slot` selection), and the
picker's limits follow it:

- `targets` and `point_targets`: the limit is the spell's count at that slot (Bless at slot 3
  picks up to 5).
- Repeats: the total is the darts, rays or beams at that slot. For Eldritch Blast the total comes
  from the caster's level, since cantrips have no slot.
- Areas whose size depends on the slot: the preview draws the size for the chosen slot.

Changing the slot after picking keeps the picks that still fit and says which were dropped, for
example "Bless at slot 1 takes 3; Oren and Bram are still chosen". The entry carries the limits
per slot (`limits: {"1": 3, "2": 4, ...}`), so the panel never works the rule out itself.

### 5.3 The palette

There is one cast button per listed spell, as now. Choosing it shows the slot, then the picker
its shape needs, using the coordinate map's existing selections (`aim_point`, `area`,
`orientation`) and two new ones:

- a **creature list**, ticked on the map up to the limit, with a count ("2 of 3");
- for repeats, a **count per creature** (+ and -), with the total shown ("3 of 4 darts").

The preview draws the area the engine will use (the owner's `_lite_pending_area_shapes`), so
the area the player sees before committing is the area that resolves.

### 5.4 The owner checks the choice

The owner (`authority/direct_actions.rs`) checks the shape the way it checks one target now:

- the spell is on the actor's list with that shape, at a slot it lists;
- a `targets` choice names distinct creatures on the map, no more than the slot's limit;
- a repeats choice names creatures on the map, and their counts total no more than the limit;
- a point is inside the map;
- each extra choice is one of the entry's options.

Everything else (range, sight, area membership) is the engine's, through the same cast as the
GM's. A refusal shows on the panel as now.

### 5.5 Effects

The Effects lane (#917) draws spell effects over the same map from the committed cast: its
targets and the area shape the engine recorded. This lane adds no drawing of its own beyond the
picker's preview. The two lanes agree the file regions in `tactical-map.js` before either edits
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
- **Panel**: a host test of `cast_choice_valid` for each shape, including repeats, slot limits
  and extra choices; browser tests of the pickers.
- **Castable list**: for each of the 106 spells, a scenario casts it from its castable entry
  through the owner, so every listed shape really binds.

## 7. Pull requests

1. This design (docs only).
2. Host: the fact `with` inputs (4.2), admission and `package_problems`. Synthetic tests.
3. **SRD Lite 0.3.33** (#747): 4.1–4.6, the catalogue test, the re-seed and re-record. One bump,
   in the recording slot. It goes before the Effects lane's first bump, so their effect steps
   are written once against the families that now measure.
4. Host and panel (#828): shape-aware `castable_spells`, owner validation, the creature-list
   selection and the pickers.
5. **SRD Lite 0.3.34** (#828): `record_srd_castable_spells` lists the 106 spells with their
   shapes, limits and choices; the free-text inputs narrowed to enums (5.1); panel cast actions
   per shape.
6. #926 to #929 (4.6), each starting with its own design note where it adds a saved record.

Each code PR runs the complete check on boat.dev and the affected Windows parts, including
`srd-scenarios-*` and `action-guarantee-*`.
