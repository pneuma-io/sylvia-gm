# Effects: one set of components, driven by Ruleset data

Design for [#917](https://github.com/pneuma-io/sylvia-gm/issues/917), 0.5's headline. Daniel asked
on 13 Dec 2026 for "the animated spell effects (alongside the fully featured TD effects and
animations) remembering these need to be part of a reusable componentized system".

Sections 1 to 4 are the product parts for Daniel. Sections 5 to 12 are for the reviewer.

## 1. In short

- **A small library of effect pieces ("components") is built into Sylvia:** a projectile, a beam,
  an area burst in each shape the engine resolves, an impact, a cue on a token, appear and
  vanish, forced movement, a lasting zone's look, and motion of a drawn prop such as a weapon.
  Every piece has a sound slot. Each piece has a moving form, a still form for reduced motion,
  and nothing at all when effects are off.
- **A Ruleset describes its effects as data.** Its package carries one file,
  `ui/effects.json`, made of "recipes": which pieces, in what order, with what colours, sizes,
  timing and sounds. "Fire Bolt is a fire-coloured orb that flies to the target and flares on a
  hit" is a recipe. A new spell or weapon needs a recipe, never new code.
- **The engine says what happened; the recipe says how it looks.** When an action commits, the
  Ruleset's mechanic names a recipe and hands over the facts the engine already worked out:
  who acted, the targets and their positions, the area, hit or miss or saved, and the damage
  type. Sylvia checks those facts against what the player is allowed to see, then plays the
  recipe over the combat map.
- **Trigger Discipline (TD) moves onto the same pieces first and looks exactly as it does now.**
  Its tracers, muzzle flash, impacts, penetration contacts and near-misses become the
  projectile and impact pieces. Its weapon-card animations (reload, bolt cycle, pump) become
  prop motion.
- **SRD Lite gets spell effects:** first Fire Bolt, Ray of Frost, Magic Missile and Fireball for
  Daniel to look at, matching the earlier effects demo; then the rest of the roster, grouped so
  most spells share a recipe and differ only in colour, size and sound.
- **The rules players already have hold for every effect:** separate volume and mute, still cues
  for reduced motion, an Off setting, brief, skippable, never blocking play, and switching
  sessions stops playback without replaying what was missed.
- **The GM is never sent effect data.** What the GM sees stays as it is for SRD Lite; TD's GM
  replies get shorter (section 9).

## 2. What a player sees

A wizard casts **Fireball** at three guards. A small glowing bead leaves the wizard and arcs to
the chosen point, the 20 ft sphere flashes outward in orange and fades, each guard who failed the
save gets a bright flare and a "−24" over the token, and a guard who saved gets a dimmer flare and
"−12". A low boom plays when the sphere bursts. The whole thing is over in under two seconds and
the player can act during it.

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
   on. *Proposal: no effects for No Ruleset campaigns in 0.5.* If wanted later, a GM tool could
   ask for a small fixed set of cues on the Party panel's portraits ("hurt", "healed", "charmed");
   that would change what the GM is sent and needs its own design.
2. **Sounds.** Today every TD sound is synthesized in the app (no audio files, nothing to
   license). *Proposal: 0.5 ships synthesized sounds only*, with the synthesizer extended so a
   sound can layer two or three tones and noise (a boom, a whoosh, a crackle), and a Ruleset
   without sounds is silent. The alternative is recorded sounds: CC0 files from Freesound
   carried in a package under `ui/sounds/`, with each file's source and licence in the package.
   The published reel used such files and sounded better; they would need choosing and checking
   one by one. Which do you want for 0.5?
3. **The look.** After the four spells exist in the real app, Daniel sees captures and accepts
   or corrects the look before the rest of the roster is made (section 12, PR 4).

Everything else here is an engineering call, made in this note.

## 4. What changes for Ruleset authors

A Ruleset that wants effects declares the engine feature `effects.v1`, adds an `effect` step to
the mechanics whose result should show something, and ships `ui/effects.json`. Builder's
Ruleset source gets an `effects` section that becomes that file, as `panel_layout` becomes
`ui/panel-layout.json`. A Ruleset without the file shows no effects and loses nothing else.

## 5. The components

Every component instance has a start time, a sound slot (played at its start, or at its
arrival for projectiles and beams), a moving form, a still form, and nothing when off. Sizes are
in map units (feet on SRD Lite's map) so effects scale with the map camera; line widths are in
screen pixels, as tracers are today. A "style" is a built-in drawing of that component; a
Ruleset picks styles and colours, it never sends drawing code.

| Component | Anchors | Styles (first set) | Moving form | Still form |
| --- | --- | --- | --- | --- |
| `projectile` | from source (or a point) to each target or a point | `orb`, `dart`, `bead`, `tracer`, `thrown` | head travels over `travel_ms` with a fading trail; optional `curve` (bend), `arc` (height), `count` and `stagger_ms`; a miss ends beside the target (section 6) | the path as a line, fading |
| `beam` | source to each target | `ray`, `lance`, `chain` (target to target) | grows to the target, holds, fades | the line, fading |
| `area_burst` | the engine's area: sphere, cylinder, cone, line or cube | `blast`, `frost`, `flash`, `shock`, `cloud` | fills the exact area from its origin outward, ring at the edge, fades | the area's outline and a light fill, fading |
| `impact` | each target, each contact point, or a point | `flare`, `shatter`, `spark`, `spall`, `tick`, `splash`, `muzzle` | short flash and particles; intensity from the target's outcome | a marker, fading |
| `token_cue` | a token | `damage`, `heal`, `buff`, `debuff`, `condition_on`, `condition_off` | ring pulse and a short label rising from the token ("−22", "Prone") | the ring and label, fading |
| `appear` / `vanish` | a point or token | `summon`, `teleport`, `smoke` | shimmer in or out | a ring, fading |
| `forced_movement` | a token's old and new position | `shove`, `pull`, `slide` | streak and fading ghost from old to new | a dashed arrow, fading |
| `lasting_zone` | a saved map zone | `cloud`, `fire`, `darkness`, `light`, `web`, `wall` | the zone's pattern with a slow drift or flicker while it exists | the pattern, still |
| `prop_motion` | a named drawing in a panel (the weapon card's rig) | keyframe tracks on the drawing's named parts | the tracks, with a caption per phase ("Magazine out") | none; the caption shows the end state |

`lasting_zone` differs from the rest: it is how the map draws a zone that is saved in the scene
(Fog Cloud, Wall of Fire), for as long as it exists, not a timed playback. Its arrival is an
ordinary timed recipe (an `appear` or `area_burst`). Its slow motion is a CSS animation on the
zone's drawing, which costs nothing per frame, and stops under reduced motion.

### Combining and timing

A recipe is an ordered list of steps. Each step is one component with its fields and:

- `start`: `after_previous` (the default) or `with_previous`. "After" means at the previous
  step's key moment: arrival for a projectile or beam, start for anything else.
- `delay_ms`: added to that (0 to 2000).
- `anchor`: `source`, `targets`, `point` or `area`. A step anchored on `targets` makes one
  instance per target, and an `after_previous` step on `targets` follows the same target's
  projectile, so Magic Missile's three flashes land with their own darts.
- `when`: which target outcomes it plays for (`hit`, `miss`, `failed`, `saved`); every outcome
  by default.
- `sound`: a name from the file's sound table, or none.

A recipe from start to last fade is at most 4 seconds; admission refuses a longer one. Effects
from one action play in their order; an event's own `delay_ms` spaces TD's rounds at the
weapon's fire rate, as today. Effects from different actions may overlap; nothing waits for an
effect, and the next action is never held.

## 6. Facts from the engine: the `effect` step and effect events

### The step

A Ruleset mechanic records an effect with a new step beside `shot_effect`:

```yaml
- effect:
    recipe: '{_spell_id}'          # a recipe name in ui/effects.json
    scene: state.spatial_scene
    snapshot: '{_cast_snapshot}'   # the snapshot the mechanic measured with
    source: '{caster_id}'          # an entity id, or omitted
    targets: '{_effect_targets}'   # [{id, outcome}], outcome: hit | miss | failed | saved
    point: '{area_origin}'         # optional map point (a Fireball's centre)
    area: '{_cast_area}'           # optional: the same area object the mechanic queried with
    params:                        # optional: a few named facts the recipe may read
      damage_type: '{damage_type}'
      label: '{_damage_label}'
    delay_ms: 0
```

The engine resolves it as it resolves `shot_effect` today, and the step is cosmetic in the same
way: a failure never undoes the mechanic. It:

1. parses the step into a typed `EffectRequest` (unknown fields, wrong kinds and out-of-range
   numbers are refused at build time by the schema validator and at run time by the parse);
2. reads each entity's position from the snapshot, so the Ruleset names ids, not coordinates;
3. admits `area` with the spatial engine's own area admission (sphere, cone, prism for lines and
   cubes, cylinder), so the effect draws exactly the area the mechanic measured;
4. applies the player-known boundary, as shots do: a target the player can't see is dropped,
   and a source the player can't see is left out, so a hidden caster's spell shows only its
   arrival;
5. for a `miss`, computes the near-miss end point beside the target with the same function
   tracers use today, so a missed Fire Bolt passes beside the target and fades before anything
   behind it;
6. records a typed `EffectEvent` on the committed action. A step whose request is invalid
   records nothing and marks the action's effects `unavailable`, which the map already reports
   for shots ("Some effects are unavailable. The action result is saved.").

`params` is a closed map of at most 8 short strings or numbers. Recipes read them by name
(`palette` from `damage_type`, a token cue's label). Nothing else in the result reaches the
frontend.

### Where SRD Lite calls it

SRD Lite resolves its 117 spells through about 45 shared families (`spell_attack_damage`,
`instantaneous_area_save_damage`, `single_target_save_damage` and so on). One `effect` step goes
at each family's resolution point, with `recipe: '{_ms}'` (the spell's id) and the family's own
targets, outcomes, area and damage type. So the effect steps are per family, and the per-spell
choice is in `ui/effects.json`.

### TD's shots

`shot_effect` stays: it is the step for a physical shot whose path, contacts and penetration the
engine has resolved. Its result becomes an `EffectEvent` of kind `shot`, carrying the cue it
carries today (origin, destination, contacts, miss, delay and TD's own colours, widths, timing
and sounds). Existing TD packages keep working unchanged.

### The typed event

```rust
#[serde(tag = "kind", rename_all = "snake_case")]
enum EffectEvent {
    Recipe { recipe: RecipeName, map_id: String, delay_ms: u32,
             source: Option<Anchor>, targets: Vec<TargetAnchor>,
             point: Option<Point>, area: Option<Area>, params: EffectParams },
    Shot(ShotCue),   // today's projection of one shot, unchanged
}
```

They are saved on the committed action under `result.effects` (replacing `result.shot_effects`):
`{version: 1, events: [...], unavailable: bool}`.

## 7. From recipe to screen

### The recipe file

`ui/effects.json`, canonical JSON like `ui/panel-layout.json`, at most 64 KiB:

```json
{
  "format": 1,
  "palettes": {
    "fire": {"core": "#FFF3D1", "glow": "#FF8A2A", "edge": "#C2410C"},
    "cold": {"core": "#F2FCFF", "glow": "#7FD8FF", "edge": "#2B8AC9"},
    "force": {"core": "#F6F0FF", "glow": "#B48CFF", "edge": "#6D3FD6"}
  },
  "sounds": {
    "boom": {"layers": [
      {"waveform": "noise", "frequency": 900, "end_frequency": 120, "duration_ms": 700, "volume": 0.7, "filter": "lowpass"},
      {"waveform": "sine", "frequency": 70, "end_frequency": 40, "duration_ms": 600, "volume": 0.5}
    ]}
  },
  "recipes": {
    "fire_bolt": {"palette": "fire", "steps": [
      {"component": "projectile", "anchor": "targets", "style": "orb", "size": 1.2, "travel_ms": 380, "sound": "whoosh"},
      {"component": "impact", "anchor": "targets", "style": "flare", "size": 4, "duration_ms": 450, "when": ["hit"], "sound": "crackle"},
      {"component": "token_cue", "anchor": "targets", "style": "damage", "label": "label", "when": ["hit"]}
    ]},
    "fireball": {"palette": "fire", "steps": [
      {"component": "projectile", "anchor": "point", "style": "bead", "size": 0.8, "travel_ms": 420, "arc": 0.25},
      {"component": "area_burst", "anchor": "area", "style": "blast", "duration_ms": 900, "sound": "boom"},
      {"component": "impact", "anchor": "targets", "style": "flare", "size": 3, "duration_ms": 400, "when": ["failed", "saved"]}
    ]},
    "acid_splash": {"use": "fire_bolt", "palette": "acid"}
  }
}
```

- `palette` is a palette name, or `{"param": "damage_type", "default": "force"}` to choose by the
  event's damage type, so one recipe serves every damage type.
- `use` makes a recipe a copy of another with only `palette`, `size_scale` or sounds changed: the
  "grouped by shape and damage type" rule. Chains of `use` are one deep.
- Colours are `#RRGGBB`; every number has a range; component, style, anchor and outcome names are
  closed enums; unknown fields are refused.

### Validation at admission

`sylvia-domain` gets `effects_file.rs`: serde structs with `deny_unknown_fields`, parsed where the
archive is admitted (beside `parse_panel_layout`), so a bad file refuses the package with the
file and the field named. It also checks that every `use` and palette resolves, that every
recipe fits in 4 seconds, and that the primary Ruleset declares `effects.v1`. Ruleset source
build checks that every literal `recipe:` in an `effect` step names a recipe in the file; a
templated name (`'{_ms}'`) is checked by the Ruleset's tests, and at run time an unknown name
marks the action's effects unavailable rather than failing.

### Resolution in the owner

The panel projection already carries the committed actions after the panel's last revision as
`shot_effects`. It becomes `effects`:
`[{action_id, revision, unavailable, effects: [ResolvedEffect]}]`.

`sylvia-app` resolves each saved `EffectEvent` against the campaign's Ruleset recipe file (read
once per package hash): it picks the recipe, applies `use` and the palette, fans steps over
targets, works out each instance's start time, and sends a flat list of component instances
with map points, colours and sound specs. A `Shot` event resolves into the instances it draws
today (a `tracer` projectile, a `muzzle` impact at the origin, and a `spark`, `spall` or `tick`
impact per contact). So:

- the frontend holds no recipe logic and no Ruleset knowledge, only components;
- the saved action keeps the facts, so a later package with a new look shows the new look;
- the projection carries only actions newer than the panel's revision, so there is no backlog.

### The frontend runtime

`shot-playback.js` becomes `effect-playback.js`: the same session scope, preferences, skip,
child-window snapshot and audio code it has today, playing component instances instead of shot
cues. A new `effect-components.js` holds the components: each is a function from (instance,
elapsed time, projection to the map) to SVG markup, with its moving and still forms. Nothing in
either file names a Ruleset, a spell or a weapon.

## 8. Rendering and cost

- **Drawn in the map's existing effect overlay,** the SVG layer in map coordinates that tracers
  use now. It scales and pans with the map camera with no extra work, needs no new layer in
  `tactical-map.js`, and works the same in the desktop app, panel windows and the WebUI.
- **Only while something plays.** One animation-frame loop runs while an effect is active and
  stops when none is, so an idle map costs nothing. Time comes from the clock, not frame
  counts, so a slow machine drops frames but never stretches an effect.
- **Cheap drawing only.** Glows are radial gradients defined once per palette, not SVG filters
  (blur is the expensive part on low-end GPUs). Particles are plain circles and lines, seeded per
  effect so redraws match. Each component has a fixed element count (a Fireball is about 60
  elements, one TD round about 14).
- **A budget per frame:** at most 600 drawn elements. When more effects overlap, particle counts
  shrink first and core shapes always draw.
- **Measured, not assumed.** The four-spell PR measures frame cost with Chrome's 6× CPU
  slowdown, in the desktop app and in the WebUI's phone layout, with a Fireball over eight
  targets and a TD ten-round burst at once. The aim is under 4 ms of script per frame. If SVG
  misses it, the components' output moves to a canvas behind the same component functions;
  nothing else changes.

## 9. Settings, windows, sessions and the GM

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
  shared today. A weapon card in its own window plays its prop motion there.
- **The GM is never sent effects.** The two places that shape an action result for the GM (the
  tool reply in `provider_turn/tool_batch.rs`, which today drops only `context`, and
  `public_action_result` for recovery) drop `effects`. SRD Lite's GM requests stay
  byte-identical (its results gain `effects`, which is dropped). TD's GM replies lose the `shot_effects` cue data they carry
  today, which the GM never needed: a deliberate change to what the GM is sent, for TD actions
  only, listed in the PR.

## 10. TD on the components

**Gunfire (PR 3).** `Shot` events resolve into `tracer`, `muzzle`, `spark`, `spall` and `tick`
instances drawn by the same geometry as today, with TD's own colours and timing. The check is
side-by-side captures of the same TD fixture burst before and after, plus the existing playback
tests moved to the new instances.

**Weapon handling.** `rig-motion.js` works out reload, cycle and fire by comparing a weapon's
saved state before and after, using TD's field names, and its phase plans name TD's three rig
drawings. In PR 3 its phase plans become `prop_motion` tracks played by the component runtime,
held beside the weapon-card drawings they animate (built-in drawings, like the panel looks), and
the state comparison stays. The comparison is deleted when TD's own package records weapon
handling as `effect` steps (`recipe: reload_magazine`, with `retained` and `needs_cycle` as
params) and carries those tracks in its `ui/effects.json`.

**What this needs from the TD thread** (arranged through the coordinator, nothing copied from
the TD vault):

1. a TD package version that adds `effect` steps to its reload, cycle and fire mechanics and an
   `ui/effects.json` with its shot styles and rig tracks; the public engine fixture is
   regenerated from it by the TD thread;
2. the list of TD's remaining effects and animations beyond today's (grenades, smoke, drones,
   wounds, whatever TD's design has), so each maps to a component or is named as a new style.

Until then TD shows exactly what it shows now.

## 11. Recorded sessions, vectors and Ruleset bytes

- **Projection field rename** (`shot_effects` to `effects`, PR 2): the five recordings that carry
  an empty `shot_effects` list, on Linux and Windows, re-recorded under the #630 procedure; the
  panel and mechanic vectors that name the field (`campaign_panels`, `audit_campaign_panels`,
  `audit_td_native_panels`, `audit_rules_update`, `action_sequence_runs`, `package_mechanic`,
  `ruleset_source`, `direct_projection_runs`), the two map fixtures and
  `tests/stop_resume/scripted-owner.cjs` updated, each diff only that field and TD's resolved
  instances.
- **TD results:** `result.shot_effects` becomes `result.effects` with `Shot` events; TD's GM replies
  lose the cue data (section 9).
- **SRD Lite bumps:** two package versions, each agreed with the coordinator and the Spatial lane
  (one bump at a time): the first adds the `effect` steps for every family and the recipes for
  the four spells; the second adds the rest of the recipes once Daniel accepts the look. Each
  carries its re-seed and re-record; spell results gain `effects`; GM requests are unchanged.
- **Product contract:** the effects paragraph widens from "TD gunfire as the first use" to spells,
  token cues and weapon handling; the coordinator updates it when the four spells land.

## 12. Pull requests

1. **This design note.**
2. **Effect events in the engine and owner:** the `effect` step, `EffectEvent`, `result.effects`,
   the `effects` projection with owner-side resolution, `effects.v1`, `ui/effects.json` admission,
   the Builder `effects` source section, and dropping effects from the GM's view. No visible
   change; the re-record above.
3. **The component runtime with TD on it:** `effect-playback.js`, `effect-components.js`, TD shots
   and weapon handling playing through the components, captures before and after.
4. **The four spells:** SRD Lite's first bump with the `effect` steps and four recipes; real
   captures (video and stills) in the app; the cost measurement. **Stop for Daniel's look.**
5. **The roster:** the second SRD Lite bump with recipes for every spell with a visible result,
   grouped by shape and damage type; then TD's remaining effects as the TD thread's package
   provides them.

## 13. Not in this item

Replay controls (deferred by the contract until there is demand); effects for No Ruleset campaigns
unless Daniel chooses them (section 3); recorded sound files unless Daniel chooses them; a canvas
renderer unless the measurement in PR 4 needs it.
