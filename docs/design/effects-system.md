# Effects: one set of components, driven by Ruleset data

Design for [#917](https://github.com/pneuma-io/sylvia-gm/issues/917), 0.5's headline. Daniel asked
on 13 Dec 2026 for "the animated spell effects (alongside the fully featured TD effects and
animations) remembering these need to be part of a reusable componentized system".

Sections 1 to 4 are the product parts for Daniel. Sections 5 to 14 are for the reviewer.

## 1. In short

- **A small library of effect pieces ("components") is built into Sylvia:** a projectile, a beam,
  an area burst in each shape the engine resolves, an impact, a cue on a token, appear and
  vanish, forced movement, the look of a lasting zone or of a lasting link between two tokens,
  and motion of a drawn prop such as a weapon.
  Every piece has a sound slot. Each piece has a moving form, a still form for reduced motion,
  and nothing at all when effects are off.
- **A Ruleset describes its effects as data.** Its package carries `ui/effects.json`, made of
  "recipes": which pieces, in what order, with what colours, sizes, timing and sounds, plus any
  prop drawings (`ui/props/`) and sound files (`ui/sounds/`) it uses. "Fire Bolt is a
  fire-coloured orb that flies to the target and flares on a hit" is a recipe; so is "a rifle
  round is a yellow tracer with sparks off cover". A new spell, weapon or Ruleset needs data,
  never new code.
- **The engine says what happened; the recipe says how it looks.** When an action commits, the
  Ruleset's mechanic names a recipe and hands over the facts the engine already worked out:
  who acted, the targets and their positions, a projectile's resolved path through cover, the
  area, hit or miss or saved, and the damage type. Sylvia checks those facts against what the
  player is allowed to see, then plays the recipe over the combat map.
- **Trigger Discipline (TD) uses the same system and looks exactly as it does now.** Its
  tracers, muzzle flash, impacts, penetration contacts and near-misses become a recipe over a
  resolved path; its weapon-card animations become prop motion over a drawing its package
  ships.
- **SRD Lite gets spell effects:** first Fire Bolt, Ray of Frost, Magic Missile and Fireball for
  Daniel to look at, matching the earlier effects demo; then the rest of the roster, grouped so
  most spells share a recipe and differ only in colour, size and sound.
- **The rules players already have hold for every effect:** separate volume and mute, still cues
  for reduced motion, an Off setting, brief, skippable, never blocking play, and switching
  sessions stops playback without replaying what was missed. An effect never shows something
  the player couldn't otherwise know.
- **The GM is never sent effect data.** What the GM sees stays as it is for SRD Lite; TD's GM
  replies get shorter (section 10).

## 2. What a player sees

A wizard casts **Fireball** at three guards. A small glowing bead leaves the wizard and arcs to
the chosen point, the 20 ft sphere flashes outward in orange and fades, each guard who failed the
save gets a bright flare, and a guard who saved gets a dimmer one. Where the action's result card
shows the damage, the number rises over the token. A low boom plays when the sphere bursts. The
whole thing is over in under two seconds and the player can act during it.

**Fire Bolt** is a fiery orb with a short trail that flies to the target and flares on a hit. On a
miss it flies just past the target and fades before anything behind it, as TD's missed shots do.
**Ray of Frost** is a pale-blue beam that snaps from caster to target, holds for a moment and
fades, with an ice-star flare at the target. **Magic Missile** fires one glowing violet dart per
missile, each on a slightly different curve, a beat apart, each landing with a small flash.

A TD burst looks as it does today: one tracer per round at the weapon's real fire rate, muzzle
flash and gas puff, sparks off cover, chips through penetrated cover, hit ticks on a character,
and misses passing just beside the target.

With **reduced motion** (the system setting, or Visuals set to "Still cues"), each effect is one
still drawing that fades: a line from caster to target, the area's outline, a marker at each
target. With **Off**, nothing is drawn; sounds follow their own volume and mute.

## 3. Decisions for Daniel

1. **No Ruleset campaigns.** They have no combat map, so there is nothing to draw spells or shots
   on. **Decided on 14 Dec: no effects for No Ruleset campaigns in 0.5.** Effects come only from
   a Ruleset that requires `effects.v1`. If wanted later, a GM tool could ask for a small fixed
   set of cues on the Party panel's portraits ("hurt", "healed", "charmed"); that would change
   what the GM is sent and needs its own design.
2. **Sounds.** The format takes either kind of sound (section 8), so this is only a content
   choice. Synthesized sounds are made in the app from a few tones and noise: no files, nothing to
   license, but they sound plain. Recorded sounds are short CC0 or CC BY files (for example from
   Freesound) carried in the package with each file's source and licence, credited in the app's
   notices; they sound better and each file has to be chosen and checked. **Decided on 14 Dec:
   recorded sounds**, chosen for quality, each with its source and licence in
   `ui/sounds/sources.json`. The synthesized form stays in the format for tests and for Rulesets
   that want it.
3. **The look.** After the four spells exist in the real app, Daniel sees captures and accepts
   or corrects the look before the rest of the roster is made (section 13, PR 5).

Everything else here is an engineering call, made in this note.

## 4. What changes for Ruleset authors

A Ruleset that wants effects declares the engine feature `effects.v1`, adds a `play_effect` step to
the mechanics whose result should show something, and ships `ui/effects.json` (with
`ui/props/` and `ui/sounds/` if its recipes use them). Builder's Ruleset source gets an
`effects` section that becomes that file, as `panel_layout` becomes `ui/panel-layout.json`. A
Ruleset without the file shows no effects and loses nothing else.

## 5. The components

Every component instance has a start time, a sound slot (played at its start, or at its
arrival for projectiles and beams), a moving form, a still form, and nothing when off. Sizes are
in map units (feet on SRD Lite's map) so effects scale with the map camera; line widths are in
screen pixels, as tracers are today. A "style" is a built-in drawing of that component; a
Ruleset picks styles and colours, it never sends drawing code (prop drawings, section 8, are
shapes, not code).

| Component | Anchors | Styles (first set) | Moving form | Still form |
| --- | --- | --- | --- | --- |
| `projectile` | source or path origin, to each target, a point or along the path | `orb`, `dart`, `bead`, `tracer`, `thrown` | head travels over `travel_ms` with a fading trail; optional `curve` (bend), `arc` (height), `count` and `stagger_ms`; along a path it follows the contacts; a miss ends beside the target (section 6) | the path as a line, fading |
| `beam` | source to each target, or along the path | `ray`, `lance`, `chain` (target to target), `tether` (soft, for care and repair) | grows to the target, holds, fades | the line, fading |
| `area_burst` | the engine's area (sphere, cylinder, cone, line, cube or a set of cells), or a segment | `blast`, `frost`, `flash`, `shock`, `cloud`, `breach` (along a segment) | fills the exact area from its origin outward, ring at the edge, fades; inside the reach the engine worked out when the area is clipped by walls; optional inner rings at the area's bands | the area's outline and a light fill, fading |
| `impact` | each target, each path contact, the path origin, a point, the aim point or a segment | `flare`, `shatter`, `splash`, `muzzle`, `ricochet`, `stop`, `spall`, `tick` | short flash and particles; size from the target's outcome and intensity | a marker, fading |
| `token_cue` | a token | `damage`, `heal`, `buff`, `debuff`, `condition_on`, `condition_off` | ring pulse and, when allowed (section 7), a short label rising from the token ("−22", "Prone") | the ring and label, fading |
| `appear` / `vanish` | a point or token | `summon`, `teleport`, `smoke`, `deploy` (mechanical), `wreck` (breaks up, leaves debris) | shimmer in or out | a ring, fading |
| `forced_movement` | each move's old and new position | `shove`, `pull`, `slide` | streak and fading ghost from old to new | a dashed arrow, fading |
| `lasting_zone` | a saved map zone, any admitted shape | `cloud`, `fire`, `darkness`, `light`, `web`, `wall`, `watch` (outline and light hatch), `fortify` (still outline) | the zone's pattern with a slow drift or flicker while it exists; a change of size or state eases over 600 ms | the pattern, still |
| `lasting_link` | two tokens the scene links | `tether`, `bond` | a line between the two tokens, following them, with a slow pulse while the link exists | the line, still |
| `prop_motion` | the source's prop drawing, in any panel showing it | keyframe tracks on the drawing's named parts | the tracks, with a caption per phase ("Magazine out") | none; the caption shows the end state |

`lasting_zone` and `lasting_link` differ from the rest: they are how the map draws something
saved in the scene, for as long as it exists, not a timed playback (section 8, "Lasting
looks"). A zone is a Fog Cloud, a Wall of Fire or a guarded area; a link is a concentration
tether, a Hex or a grapple. Each is drawn from the scene as the player knows it at every map
update, so when a saved zone grows, shrinks or changes state (a cloud that spreads, then fades),
the drawing follows it, easing from the old size and look to the new one. Their arrival and end
are ordinary timed recipes (an `appear` or `area_burst`, a `vanish`). Slow motion is a CSS
animation on the drawing, which costs nothing per frame, and stops under reduced motion.

**Adding a style.** A new look that no style covers is one new function in
`effect-components.js` beside its component's other styles, with its moving and still forms, its
name added to that component's closed style list in the recipe file's parser, and a capture in
the PR. Never a new component for a new look, and never a component per Ruleset.

### Combining and timing

A recipe is an ordered list of steps. Each step is one component with its fields and:

- `start`: `after_previous` (the default) or `with_previous`. "After" means at the previous
  step's key moment: arrival for a projectile or beam, start for anything else.
- `delay_ms`: added to that (0 to 2000).
- `anchor`: `source`, `targets`, `point`, `aim`, `area`, `segment`, `moves`, `path`,
  `path_origin` or `path_contacts`. A step anchored on `targets` makes one instance per target,
  and an `after_previous` step on `targets` follows the same target's projectile, so Magic
  Missile's three flashes land with their own darts. A step on `path_contacts` makes one
  instance per contact, each at the moment the projectile reaches it, and a step on `moves` one
  per moved token.
- `when`: which target outcomes (`hit`, `critical`, `miss`, `failed`, `saved`) or, on
  `path_contacts`, which contact kinds (`character`, `cover`, `penetration`, `stop`) it plays for;
  all by default.
- `sound`: a name from the file's sound table, or none.

A recipe from start to last fade is at most 4 seconds; admission refuses a longer one. Effects
from one action play in their order; an event's own `delay_ms` spaces TD's rounds at the
weapon's fire rate, as today (the spacing is a fact the mechanic works out from the weapon, not
a look). Effects from different actions may overlap; nothing waits for an effect, and the next
action is never held.

## 6. Facts from the engine: one step, one event

### The `play_effect` step

A Ruleset mechanic records an effect with one step, `play_effect` (not plain `effect`, which is
already an ordinary key in Ruleset data, such as a condition level's text):

```yaml
- play_effect:
    recipe: '{_spell_id}'          # a recipe name in ui/effects.json
    scene: state.spatial_scene
    snapshot: '{_cast_snapshot}'   # the snapshot the mechanic measured with
    source: '{caster_id}'          # an entity id, or omitted
    targets: '{_effect_targets}'   # [{id, outcome, intensity}], outcome: hit | critical | miss | failed | saved
                                   #   intensity: optional 1 to 4 (a distance band, a degree of effect)
    point: '{area_origin}'         # optional map point (a Fireball's centre, where a thrown flask landed)
    aim_point: '{_aim_point}'      # optional: where it was aimed, when it landed elsewhere
    area: '{_cast_area}'           # optional: the same area object the mechanic queried with,
                                   #   or {kind: cells, cells: [[x, y], ...]}; optional bands: [radius, ...]
    area_clip: line_of_effect      # optional: draw only what the area reaches from its origin
    segment: '{_border_id}'        # optional: a geometry id, such as a wall section or a door
    moves: '{_pushed}'             # optional: [{id, from}], tokens moved by the mechanic
    path:                          # optional: a resolved physical path
      origin: '{actor.muzzle}'
      target: '{_target_id}'       # the entity or zone it was aimed at
      target_kind: entity          # entity | zone
      destination: '{aim_point}'
      contacts: '{_round_contacts}' # [{kind: entity|geometry, id, point, cue}], cue: character | cover | penetration | stop
      miss: '{_round_missed}'
    params:                        # optional: named facts the recipe may read (section 7)
      damage_type: damage_type
    delay_ms: '{_round_delay}'
```

The engine resolves it as it resolves shots today, and the step is cosmetic in the same way: a
failure never undoes the mechanic. It:

1. parses the step into a typed `EffectRequest` (unknown fields, wrong kinds and out-of-range
   numbers are refused at build time by the schema validator and at run time by the parse);
2. reads each entity's position from the snapshot, so the Ruleset names ids, not coordinates;
3. admits `area` with the spatial engine's own area admission (sphere, cone, prism for lines and
   cubes, cylinder), so the effect draws exactly the area the mechanic measured. A cell set is
   admitted as cells inside the map on its grid (at most 1,024); `bands` are up to four radii
   inside a sphere or cylinder, each smaller than the last. With `area_clip: line_of_effect` the
   engine works out the area's reach from its origin past the scene's player-known blocking
   geometry (a fan of rays through the compiled scene, at most 256 points; spheres, cylinders and
   cones, whose areas spread from a point) and records it as a polygon in the area, so a blast in a corridor stops at its walls and the drawing never shows
   a wall the player doesn't know about. The other anchors are admitted the same way:
   - `segment` names a geometry the player knows; the engine records the long edge of its box,
     through the middle of its short side, as two points;
   - `aim_point` is admitted like `point`;
   - each of `moves` names a visible entity; its new position is read from the snapshot and its
     old one is `from`, so the event holds both ends of a shove, a pull or a slide;
4. admits `path` exactly as `shot_effect` does today: every contact names a known, visible
   entity or geometry inside the map, and a missed path gets the near-miss end point beside its
   target, clipped before the first visible obstacle. So a missed Fire Bolt and a missed rifle
   round use the same rule;
5. applies the player-known boundary to everything it records: a target the player can't see is
   dropped, a source the player can't see is left out (a hidden caster's spell shows only its
   arrival), a path whose source, aim or any contact is hidden is dropped, a segment or move the
   player can't see is dropped, and `params` are read only from the action's published result
   (section 7);
6. records a typed `EffectEvent` on the committed action. A step about nothing the player can
   see records nothing and marks nothing, so what reaches the page is the same as for an action
   with no such step: an `unavailable` mark would tell the player that something hidden
   happened. A step whose request is invalid (an unknown id, an area or point off the map, a
   malformed field, a recipe that is not a name) records nothing and marks the action's effects
   `unavailable`, which the map already reports ("Some effects are unavailable. The action
   result is saved."). The Ruleset check reports a literal `recipe` that is not a recipe name
   (1 to 64 of `a-z`, `0-9`, `_`, `.` and `-`) when the Ruleset is built, and, once the recipe
   file exists, a literal recipe the file doesn't define; a templated name is checked when it
   runs.

**Limits**, each a bound on what one Ruleset step may hand the page, not on play:

| Limit | Value | Over it | Why |
| --- | --- | --- | --- |
| Events per action | 256 | the step is invalid | the shot projection's bound since 0.4.1; a ten-round burst is 10 |
| Targets and moves per event | 64 each | the first 64 the player can see are kept | one draw per target; a Fireball over a crowd still shows |
| Params per event | 8 | the step is refused by the Ruleset check, the rest ignored at run time | params choose looks (section 7); 8 is more than any recipe reads |
| Param text | 32 characters | that param is left out | a damage type or a kind, never prose |
| `delay_ms` | 0 to 60,000 | the step is invalid | a minute at the slowest fire rate; anything longer is a mistake |
| Cells per area | 1,024 | the step is invalid | a 32 by 32 patch, the scene's own cell-set zone limit |
| Bands per area | 4 | the step is invalid | rings inside a blast; more can't be told apart |
| `intensity` | 1 to 4 | the step is invalid | a degree the recipe scales by |
| Reach points | 64 for a whole turn, at least 8 for a cone | | a smooth outline at the map's sizes |

None of these can stop or refuse a player: a step past one shows less, never blocks the action,
which is why they live here and not in the harness limits register (the same as the shot
projection's bound).

### The event

```rust
struct EffectEvent {
    recipe: RecipeName,
    map_id: String,
    delay_ms: u32,
    source: Option<Anchor>,          // {id, point}
    targets: Vec<TargetAnchor>,      // {id, point, outcome, intensity, miss_point}
    point: Option<Point>,
    aim_point: Option<Point>,
    area: Option<Area>,              // tagged: sphere | cone | prism | cylinder | box | cells,
                                     //   with optional bands and reach (a polygon)
    segment: Option<Segment>,        // {id, from, to}
    moves: Vec<Move>,                // {id, from, to}
    path: Option<Path>,              // {origin, contacts: [{point, cue}], destination, miss}
    params: EffectParams,            // at most 8 short strings or numbers
}
```

Facts only: no colour, size, timing or sound. Saved on the committed action under
`result.effects` as `{version: 1, events: [...], unavailable: bool}`. Every field after
`targets` is optional, so the fields added after the first engine PR (`aim_point`, `segment`,
`moves`, `intensity`, cells, bands, reach and the `critical` outcome) keep version 1.

### Any mechanic, any number of times

A mechanic may record several `play_effect` steps, and any mechanic may record one: an attack,
a reaction, a step the Ruleset runs at a turn's end. Effects play in the order the action
recorded them, each after its own `delay_ms`. Prop motion hangs off whichever event names its
recipe, so a prop can move as part of an attack (the attack's effects, then its prop's
motion), not only in an action of its own.

### What the player knows is the scene's

Effects never decide what the player knows. Every position, source, target, segment, move and
zone comes from the scene's player-known view, the same one the map draws from: an entity,
geometry or zone the player knows has a player display, and nothing else is shown. A Ruleset
with its own knowledge model keeps that view as the player side's knowledge, and effects follow
it: a hidden caster's area spell shows only where it lands, a zone only an enemy knows about is
never drawn, and a creature shown at the position the player knows anchors there, never at its
true one. An event about something the player side can't know is left out by the same rule.

### Where SRD Lite calls it

SRD Lite resolves its 117 spells through about 45 shared families (`spell_attack_damage`,
`instantaneous_area_save_damage`, `single_target_save_damage` and so on). One `play_effect` step goes
at each family's resolution point, with `recipe: '{_ms}'` (the spell's id) and the family's own
targets, outcomes, area and damage type. So the effect steps are per family, and the per-spell
choice is in `ui/effects.json`.

### TD, and the frozen `shot_effect` step

TD's shots become `play_effect` steps with a `path`, `delay_ms` at the fire rate, and a recipe in
TD's `ui/effects.json` holding today's look (tracer colour and width, travel and impact times,
the muzzle, ricochet, stop, spall and tick impacts with their colours, and the sounds). Nothing
about a shot needs a second path: penetration contacts are path contacts, and per-round spacing
is the event's `delay_ms`.

`shot_effect` is **frozen**: no new fields, and new Rulesets use `play_effect`. Until TD's package
moves over (section 11), the step keeps saving exactly what it saves today, `result.shot_effects`,
so no recorded TD result changes. The owner reads each saved shot cue into the same
`EffectEvent` when it resolves effects: its origin, contacts, destination and miss become a
`path`, its delay the event's `delay_ms`, and its recipe is the built-in `shot_effect` recipe. That
recipe reproduces today's look exactly by taking its colours, widths, times and sounds from the
step's own inline `style`, which the saved cue already holds and the reading passes on in one
optional field, `shot_style`. It is the only look data an event ever carries, and it goes when
the reading goes. TD has not shipped to players, so no player's saved campaign pins a TD
package that uses it; once TD's own packages and the public fixtures use `play_effect`, the step,
the reading, `shot_style` and the built-in recipe are deleted, before 0.5 ships if no released
package uses them.

**Old saved results** need nothing extra: the reading above is the same for any saved cue, and
the projection carries only actions newer than the panel's last revision anyway, so nothing
saved before an upgrade is replayed. The GM's view drops the key (section 10).

## 7. What effects may show: labels and params

The player-known boundary covers everything an event carries:

- **Positions** come only from the player-known scene (section 6, step 5).
- **`params`** name fields of the action's published result, the same values the action's
  public context gives: `params: {damage_type: damage_type}` reads the published
  `damage_type`. A field the mechanic did not publish (spatial results, private state, anything
  outside an explicit `publish`) is not available, and the param is left out. Params choose looks
  (a palette by damage type), and a label may repeat one the card already shows; they are not
  a way to show new text.
- **Labels.** A `token_cue` may show a short label ("−24", "Prone"). The owner draws it only when
  that exact text appears in the action's result card as the viewer receives it, which is what
  the player already sees for that action. So a Ruleset that hides an enemy's hit points, by not
  showing their damage in its card, never shows a damage label either; a hidden creature has no
  token cue at all (it is not a target the player can see); and a WebUI player, a panel window or
  any other viewer gets the labels of the card it is shown. The recipe chooses which value a
  label shows by naming one of the event's params (`"label": "damage_dealt"`), and the owner
  draws it only when that value is also one of the card's summary or detail values; the recipe
  cannot supply text.

## 8. The package files

### `ui/effects.json`

Canonical JSON like `ui/panel-layout.json`, at most 64 KiB:

```json
{
  "format": 1,
  "palettes": {
    "fire": {"core": "#FFF3D1", "glow": "#FF8A2A", "edge": "#C2410C"},
    "cold": {"core": "#F2FCFF", "glow": "#7FD8FF", "edge": "#2B8AC9"}
  },
  "sounds": {
    "boom": {"layers": [
      {"waveform": "noise", "frequency": 900, "end_frequency": 120, "duration_ms": 700, "volume": 0.7, "filter": "lowpass"},
      {"waveform": "sine", "frequency": 70, "end_frequency": 40, "duration_ms": 600, "volume": 0.5}
    ]},
    "rifle_shot": {"file": "ui/sounds/rifle-shot.mp3", "volume": 0.65}
  },
  "props": {
    "bolt_rifle": {"drawing": "ui/props/bolt-rifle.svg"}
  },
  "recipes": {
    "fire_bolt": {"palette": "fire", "steps": [
      {"component": "projectile", "anchor": "targets", "style": "orb", "size": 1.2, "travel_ms": 380, "sound": "whoosh"},
      {"component": "impact", "anchor": "targets", "style": "flare", "size": 4, "duration_ms": 450, "when": ["hit"]},
      {"component": "token_cue", "anchor": "targets", "style": "damage", "label": "damage_dealt", "when": ["hit"]}
    ]},
    "fireball": {"palette": "fire", "steps": [
      {"component": "projectile", "anchor": "point", "style": "bead", "size": 0.8, "travel_ms": 420, "arc": 0.25},
      {"component": "area_burst", "anchor": "area", "style": "blast", "duration_ms": 900, "sound": "boom"},
      {"component": "impact", "anchor": "targets", "style": "flare", "size": 3, "duration_ms": 400, "when": ["failed", "saved"]}
    ]},
    "acid_splash": {"use": "fire_bolt", "palette": "acid"},
    "rifle_round": {"palette": {"core": "#FFF4DC", "glow": "#F2C14E", "edge": "#F2C14E"}, "steps": [
      {"component": "impact", "anchor": "path_origin", "style": "muzzle"},
      {"component": "projectile", "anchor": "path", "style": "tracer", "width": 2, "travel_ms": 90, "start": "with_previous", "sound": "rifle_shot"},
      {"component": "impact", "anchor": "path_contacts", "style": "ricochet", "color": "#8D99AE", "duration_ms": 140, "when": ["cover"]}
    ]},
    "reload_magazine": {"steps": [
      {"component": "prop_motion", "anchor": "source", "phases": [
        {"caption": "Magazine release", "duration_ms": 300, "tracks": [
          {"part": "feed", "keyframes": [{"y": 0}, {"y": 7}]}
        ]}
      ]}
    ]}
  }
}
```

The `props` table and `prop_motion` steps are admitted from PR 4 (prop motion); until then a
file with them is refused.

- `palette` is a palette name, an inline palette, or `{"param": "damage_type", "default": "force"}`
  to choose by the event's damage type, so one recipe serves every damage type.
- `use` makes a recipe a copy of another with only `palette`, `size_scale` (0.25 to 4) or sounds
  changed (`"sounds": {"whoosh": "hiss"}`, a sound the copied steps play and its replacement):
  the "grouped by shape and damage type" rule. Chains of `use` are one deep.
- Prop keyframes are typed numbers (`x`, `y`, `rotate`, `scale`, `opacity`, `offset`) and a named
  easing, never CSS text.
- Colours are `#RRGGBB`; every number has a range; component, style, anchor, outcome and easing
  names are closed enums; unknown fields are refused.

**Step fields.** Every step has `component`, `anchor` and `style`, and may have `start`,
`delay_ms` (0 to 2000), `when` and `sound`. The look fields a component draws with are the only
others it accepts:

| Component | Anchors | Look fields | Default `duration_ms` |
| --- | --- | --- | --- |
| `projectile` | `targets`, `point`, `aim`, `path` | `size`, `width`, `color`, `travel_ms` (400), `duration_ms` (its fade), `curve`, `arc`, `count`, `stagger_ms` | 300 |
| `beam` | `targets`, `path` | `width`, `color`, `travel_ms` (200), `duration_ms` (its hold; a 250 ms fade follows) | 300 |
| `area_burst` | `area`, `segment` | `color`, `duration_ms` | 900 |
| `impact` | `targets`, `path_contacts`, `path_origin`, `point`, `aim`, `segment` | `size`, `color`, `duration_ms` | 400 |
| `token_cue` | `targets`, `source` | `color`, `duration_ms`, `label` | 1200 |
| `appear`, `vanish` | `point`, `source`, `targets` | `size`, `color`, `duration_ms` | 700 |
| `forced_movement` | `moves` | `width`, `color`, `duration_ms` | 500 |

Ranges: `size` 0.1 to 60 map units, `width` 0.5 to 12 pixels, `travel_ms` up to 3000,
`duration_ms` up to 4000, `curve` -1 to 1, `arc` 0 to 2, `count` 1 to 10, `stagger_ms` up to
1000. A volley's key moment is its last dart's arrival. `when` lists outcomes only on a
`targets` step and contact kinds only on a `path_contacts` step. A `label` is an event
param name (`a-z`, `0-9`, `_`), shown as section 7 says. Recipe, palette, sound, lasting and state names follow the
engine's recipe name rule (1 to 64 of `a-z`, `0-9`, `_`, `.` and `-`). A file has at most 64
palettes, 64 sounds, 512 recipes and 128 lasting entries; a recipe has 1 to 16 steps.

### Lasting looks

`ui/effects.json` has one more table, `lasting`, saying how the map draws the zones and links
saved in the scene. Each entry picks a `kind` (a zone's player display `kind`, or a link's own
`kind`), then a component, a style and a palette, with a look per `state`:

```json
"lasting": {
  "fog_cloud": {"component": "lasting_zone", "style": "cloud", "palette": "mist",
                "states": {"dense": {"opacity": 0.85}, "fading": {"opacity": 0.4}}},
  "guarded": {"component": "lasting_zone", "style": "watch", "palette": "ally"},
  "concentration": {"component": "lasting_link", "style": "tether", "palette": "arcane"}
}
```

A zone drawn this way is any shape the scene admits, a set of cells included
(`{"kind": "cells", "cells": [...], "elevation", "height"}`, #934). A link is one entry of an
entity's player display `links` (`[{"to": "<entity id>", "kind": "hex", "state": "steady"}]`,
at most eight, #935), drawn from the entity holding it to `to`; the player-known view drops a
link whose `to` the player doesn't know. Both are spatial scene format additions owned by the
Spatial lane, which agreed these shapes with this lane. A kind with no entry is drawn as the
map draws zones today.

### Prop drawings: `ui/props/*.svg`

A prop is a drawing a panel shows for an entity, such as a weapon on its card, a spellbook, a bow
or a dice tower. The entity's panel data names it (`"prop": "bolt_rifle"`, a key of the file's
`props`), so which drawing a weapon gets is the Ruleset's data, set wherever it builds the
entity.

A drawing is a restricted SVG, at most 32 KiB and 400 elements, with named parts
(`data-part="bolt-handle"`) that prop tracks move. At admission it is parsed with `roxmltree` (a
small read-only XML parser, the reason for the new dependency) and accepted only if:

- the root is `<svg>` with a `viewBox`, and every element is one of `g`, `path`, `rect`,
  `circle`, `ellipse`, `line`, `polyline`, `polygon`, `linearGradient`, `radialGradient`, `stop`
  and `defs`;
- every attribute is a geometry, paint, stroke, opacity, gradient or `transform` attribute, an
  `id`, or `data-part`; paints are `#RRGGBB`, `none`, `currentColor` or `url(#local-id)`;
  transforms use only `translate`, `rotate`, `scale` and `matrix` with numbers;
- there is no script, `style`, `foreignObject`, `image`, `use`, `href`, event attribute,
  external reference, entity declaration or processing instruction;
- every part a recipe's prop track names exists in the drawing it animates.

The owner sends the drawing re-serialized from the parsed, checked tree, never the original
bytes, so what reaches a page is only what the checks allowed.

### Sounds: synthesized or packaged

A sound table entry is one of two shapes, and the slot takes either:

- **Synthesized:** `{"layers": [...]}`, one to four layers, each a waveform (`noise`, `sine`,
  `triangle`, `square`, `sawtooth`), start and end frequency, duration (10 to 2000 ms), volume, an
  optional attack, and an optional `lowpass`, `highpass` or `bandpass` filter. Today's TD sounds
  are one-layer synthesized sounds.
- **Packaged:** `{"file": "ui/sounds/<name>.mp3", "volume": 0.65}`. Files are MP3 or 16-bit PCM
  WAV (both decode in WebView2, WebKitGTK and phone browsers), at most 256 KiB each and 4 MiB per
  package, and at most 4 seconds long. Admission checks the path, size and file header; the page
  decodes each file once per package hash and caches it, and a file that fails to decode plays as
  silence and never blocks anything.

Every packaged file needs an entry in `ui/sounds/sources.json`: title, author, source URL, licence
and attribution text. Licences are limited to `CC0-1.0`, `CC-BY-3.0`, `CC-BY-4.0` and the
publisher's own work (`own-work`, the only one that may leave `source_url` empty); a CC BY
entry needs its attribution text. Admission refuses a file without an entry, an entry for a file
no sound plays, or another licence:

```json
{"files": {"ui/sounds/rifle-shot.mp3": {"attribution": "Rifle shot by A. Person, CC BY 4.0",
  "author": "A. Person", "licence": "CC-BY-4.0", "source_url": "https://example.org/rifle-shot",
  "title": "Rifle shot"}}, "format": 1}
``` The
release build adds every CC BY attribution from the packages it ships to the release's
third-party notices, and the app's About screen lists each installed package's sound credits, so
an attribution travels with every copy. A Ruleset without sounds is silent; Sylvia adds none.

### Admission

`sylvia-domain` gets `effects_file.rs`: serde structs with `deny_unknown_fields` for
`ui/effects.json` and `ui/sounds/sources.json`, the prop drawing checks, and the sound file
checks, run where the archive is admitted (beside `parse_panel_layout`), so a bad file refuses
the package with the file and the field named. It also checks that every `use`, palette, sound,
prop and prop part resolves, that every recipe fits in 4 seconds, that every file under `ui/props/`
and `ui/sounds/` is used, and that the primary Ruleset declares `effects.v1`. Ruleset source
build (the Builder source's `effects` section, which becomes `ui/effects.json` and adds
`effects.v1`) checks that every literal `recipe:` in a `play_effect` step names a recipe in the file; a
templated name (`'{_ms}'`) is checked by the Ruleset's tests, and at run time an unknown name
marks the action's effects unavailable rather than failing.

## 9. From event to screen

### Resolution in the owner

The panel projection already carries the committed actions after the panel's last revision, as
`shot_effects`. It becomes `effects`: `[{action_id, revision, unavailable, effects:
[ResolvedEffect]}]`.

`sylvia-app` resolves each saved `EffectEvent` against the campaign's Ruleset recipe file (read
once per package hash): it picks the recipe, applies `use` and the palette, fans steps over
targets and contacts, works out each instance's start time, checks each label against the
viewer's result card, and sends a flat list of component instances with map points, colours and
sound names. The frontend fetches a package's prop drawings and sound files once per package
hash through one owner command and caches them. So:

- the frontend holds no recipe logic and no Ruleset knowledge, only components;
- the saved action keeps the facts, so a later package with a new look shows the new look;
- the projection carries only actions newer than the panel's revision, so there is no backlog;
- lasting looks are resolved from the scene at every map update, not from actions, so opening a
  campaign shows every zone and link that exists, and nothing that has ended.

### The frontend runtime

`shot-playback.js` becomes `effect-playback.js`: the same session scope, preferences, skip,
child-window snapshot and audio code it has today, playing component instances instead of shot
cues, with packaged sounds played from the cache beside synthesized ones. A new
`effect-components.js` holds the components: each style is a function from (instance, elapsed
time, projection to the map) to SVG markup, with its moving and still forms. `prop_motion` plays
its tracks with the Web Animations API on the prop drawing's named parts. Nothing in either file
names a Ruleset, a spell or a weapon.

Effects reach the screen from one place: `startPendingEffects` in `panel-host.js`, which hands an
action's records to `effect-playback.js`. Every instance's start time counts from that moment,
not from when the action committed, so holding the release holds the whole effect with its
timing intact. When the GM's response reaches the player in beats (#956), the effect is released
with its beat there and nowhere else; panel windows draw what the main window released.

### Rendering and cost

- **Drawn in the map's existing effect overlay,** the SVG layer in map coordinates that tracers
  use now. It scales and pans with the map camera with no extra work, needs no new layer in
  `tactical-map.js`, and works the same in the desktop app, panel windows and the WebUI.
- **Only while something plays.** One animation-frame loop runs while an effect is active and
  stops when none is, so an idle map costs nothing. Time comes from the clock, not frame
  counts, so a slow machine drops frames but never stretches an effect.
- **Cheap drawing only.** Glows are radial gradients defined once per palette, not SVG filters
  (blur is the expensive part on low-end GPUs). Particles are plain circles and lines, seeded per
  effect so redraws match. Each style has a fixed element count (a Fireball is about 60 elements,
  one TD round about 14).
- **A budget per frame:** at most 600 drawn elements. When more effects overlap, particle counts
  shrink first and core shapes always draw.
- **Measured, not assumed.** The four-spell PR measures frame cost with Chrome's 6× CPU slowdown
  in the desktop app, and on the WebUI at phone size on a second device over the network (or the
  browser's phone and slow-network emulation where no second device is free), since the
  instances travel in the projection: a Fireball over eight targets and a TD ten-round burst at
  once, plus the projection's size and arrival time. The aim is under 4 ms of script per frame.
  If SVG misses it, the styles' output moves to a canvas behind the same style functions; nothing
  else changes.

## 10. Settings, windows, sessions and the GM

- **Settings** stay where they are (the map's Effects menu) and apply to every effect: Visuals
  (`Animated`, `Still cues`, `Off`; today's "Moving tracers" and "Static lines" renamed), Volume,
  Mute, and "Skip current effects". The saved preference keeps its key, so players keep their
  choice. The system's reduced-motion setting makes `Still cues` the default and cancels prop
  motion, as it does today.
- **Brief, skippable, non-blocking:** the 4-second recipe cap; Skip stops every drawing and
  sound; no action waits for an effect.
- **Session switch:** leaving a campaign or session clears what is playing and forgets what was
  seen. Returning starts from the current revision, so nothing missed is replayed.
- **A panel in its own window:** the main window owns playback and sound; a map in its own
  window receives the active instances with their start times and draws them, as shot cues are
  shared today. A prop in its own window plays its motion there.
- **The GM is never sent effects.** The two places that shape an action result for the GM (the
  tool reply in `provider_turn/tool_batch.rs`, which today drops only `context`, and
  `public_action_result` for recovery) drop `effects` and `shot_effects`. SRD Lite's GM requests
  stay byte-identical (its results gain `effects`, which is dropped). TD's GM replies lose the
  shot cue data they carry today, which the GM never needed: a deliberate change to what the GM
  is sent, for TD actions only. The PR gives the before and after token count for one TD burst.

## 11. TD on the components

**Gunfire.** In PR 3, the frozen `shot_effect` reading (section 6) resolves through the built-in
`shot_effect` recipe into `muzzle`, `tracer`, `ricochet`, `stop`, `spall` and `tick` instances
drawn by the same geometry as today, with TD's own colours and timing. The check is side-by-side
captures of the same TD fixture burst before and after, plus the existing playback tests moved
to the new instances.

**Weapon handling.** `rig-motion.js` works out reload, cycle and fire by comparing a weapon's
saved state before and after, using TD's field names, and draws TD's three rigs from drawings
built into the app. In the end state, TD's mechanics record `play_effect` steps for every
handling phase, from whichever action the handling happens in (section 6, "Any mechanic, any
number of times"), its `ui/effects.json` holds the
prop tracks, its `ui/props/` holds the rig drawings, and its weapon data names each weapon's
prop. Until that package exists, `rig-motion.js` and its drawings stay as they are, frozen in
the same way as `shot_effect`. They are deleted in the PR that brings in TD's new package and the
regenerated public fixtures; TD has not shipped, so no saved player campaign needs them.

**What this needs from the TD thread** (arranged through the coordinator; nothing from TD's
private material goes into a public PR beyond generic component and style names):

1. a TD package version with `play_effect` steps for its shots (with `path`), reload, cycle and fire;
   an `ui/effects.json` with its shot and weapon-handling recipes; its rig drawings under
   `ui/props/`; and each weapon's `prop` in its data. The public engine fixtures are regenerated
   from it by the TD thread;
2. the list of TD's remaining effects and animations beyond today's, read in place as a private
   local file, so each maps to a component and style or is named as a new style. Done: every
   item maps to the components above. That list is what added the following generic pieces,
   each of which SRD Lite or any other Ruleset can use too:
   - **an area clipped by walls** (`area_clip: line_of_effect`): a Fireball in a corridor;
   - **bands inside an area** and a target's **intensity**: rings inside a blast, and a
     stronger flash on a target nearer its centre;
   - **the `critical` outcome**: a critical hit's stronger impact;
   - **cell-set areas and zones**: an area made of grid squares;
   - **lasting zones that follow the saved zone**: a spreading Fog Cloud, a Darkness that
     fades;
   - **lasting links**: a concentration tether, Hex, a grapple;
   - **segments**: a Shatter on a door, a wall section breaking (`breach`);
   - **an aim point**: a thrown object that lands short or wide shows the aim and the landing;
   - **moves**: a shove, a pull, Thunderwave's push;
   - styles `tether`, `bond`, `deploy`, `wreck`, `watch` and `fortify`.

**Not effects.** Four things on that list belong to the map, not to effects:
- a door's swing, and a wall section that becomes an opening, are changes to the scene's
  geometry, drawn by the map (an effect marks the moment with an `impact` or `breach` on the
  segment);
- a cloud cutting sightlines is the scene's sight rules;
- stance (crouching, prone) is token art from the display's `stance`;
- a marker where something was last seen is part of the player-known view itself (above).

These go to the Spatial lane and the TD thread, as do the two scene additions above (cell-set
zones and the display's `links`). Until the scene has them, a cell-set area can still play as a
timed `area_burst` when it is set, and a link shows as a condition on each token.

Until TD's package moves over, TD shows exactly what it shows now.

## 12. Recorded sessions, vectors and Ruleset bytes

Each re-record or package bump takes a line in the 0.5 recording slots first, after merging main
in, one lane at a time.

- **Projection field rename** (`shot_effects` to `effects`, PR 3): the five recordings that carry
  an empty `shot_effects` list, on Linux and Windows, re-recorded under the #630 procedure; the
  panel and mechanic vectors that name the field (`campaign_panels`, `audit_campaign_panels`,
  `audit_td_native_panels`, `audit_rules_update`, `action_sequence_runs`, `package_mechanic`,
  `ruleset_source`, `direct_projection_runs`), the two map fixtures and
  `tests/stop_resume/scripted-owner.cjs` updated, each diff only that field and TD's resolved
  instances.
- **TD results:** unchanged; `result.shot_effects` stays until TD moves to `play_effect`, so the
  recorded 0.4.1 TD vectors keep passing as they are. TD's GM replies lose the cue data (PR 2,
  section 10).
- **SRD Lite bumps:** two package versions, each agreed with the coordinator and the Spatial lane
  (one bump at a time): the first adds the `play_effect` steps for every family and the recipes for
  the four spells; the second adds the rest of the recipes once Daniel accepts the look. Each
  carries its re-seed and re-record; spell results gain `effects`; GM requests are unchanged.
- **Product contract:** the effects paragraph widens from "TD gunfire as the first use" to spells,
  token cues and weapon handling, with the rule that an effect shows nothing the player couldn't
  otherwise know; the coordinator updates it when the four spells land.

## 13. Pull requests

1. **This design note.**
2. **Effect events in the engine:** the `play_effect` step with `path`, `EffectEvent`,
   `result.effects`, `effects.v1`, and dropping effects (and TD's shot cues) from the GM's view.
   Nothing visible changes, no session is re-recorded, and no package uses the step yet.
   **2b. Event additions:** `aim_point`, `segment`, `moves`, target `intensity`, the `critical`
   outcome, cell-set areas, bands and `area_clip` in the step and the event, with engine tests.
   Small and engine-only, before PR 3 fixes the file format.
3. **The package files and the component runtime with TD on it**, in two PRs:
   - **3a. The file format:** `ui/effects.json` (with its `lasting` table), `ui/sounds/` and
     `ui/sounds/sources.json` admission, and the Builder `effects` source section. Nothing a
     player sees changes. TD can build its package against it once it is on main.
   - **3b. The runtime:** owner-side resolution with the frozen shot reading and the `effects`
     projection (the re-record above), `effect-playback.js`, `effect-components.js`, and TD's
     shots playing through the built-in `shot_effect` recipe, with captures before and after.
4. **Prop motion:** the `props` table, `ui/props/` admission (refused until then), the
   `prop_motion` component and the asset command; TD's weapon handling moves over when TD's
   package arrives (section 11). With packaged sounds playing for the first time, one MP3 and one
   WAV are played in a real Linux AppImage build and in the Windows build. A file that can't be
   decoded plays as silence, so nothing else would show a missing decoder. A format that fails in
   either build is fixed in the bundle or dropped from admission before any package ships it.
   The Linux bundle carries only the GStreamer plugins in `MEDIA_PLUGINS` (`xtask/src/build.rs`),
   and none of them reads WAV or MP3: PR 4 adds `wavparse`, `audioparsers` and `mpg123`, and the
   release's third-party notices cover their libraries as they cover the bundled GStreamer ones.
   Once `serde_path_to_error` is on main, the file check uses it, so an unknown style, component
   or variant names its field and not only its step.
5. **The four spells:** SRD Lite's first bump with the `play_effect` steps and four recipes; real
   captures (video and stills) in the app; the cost measurement. A test checks that every literal
   `play_effect` recipe in a shipped Ruleset's runtime is in its `ui/effects.json`, as the
   Builder source check does for a new Ruleset. Builder's BUILD RULESET skill gains the format
   (palettes, sounds, recipes, steps, components, anchors and styles, with one example), so Builder
   writes an `effects` section from the guide and not by trial against refusals. **Stop for
   Daniel's look.**
6. **The roster:** the second SRD Lite bump with recipes for every spell with a visible result,
   grouped by shape and damage type; then TD's remaining effects as the TD thread's package
   provides them.

## 14. Not in this item

Replay controls (deferred by the contract until there is demand); effects for No Ruleset campaigns
unless Daniel chooses them (section 3); a canvas renderer unless the measurement in PR 5 needs it.
