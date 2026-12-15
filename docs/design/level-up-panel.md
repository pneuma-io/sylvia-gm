# Level Up panel (#1016)

Status: proposal, waiting for sign-off on the panel's look and the chat behaviour. Nothing is built yet.

## The problem

In a playtest, the Plan's milestone award ran (`award_srd_advancement`), and then the GM asked out of
character which class the next level should go in. The SRD Lite guide tells it to do that: "resolve
the player's choices before using `level_up_srd_character`". There is no player-facing way to make
those choices, so the GM runs a questionnaire.

## What the Ruleset already does, and what it doesn't

`level_up_srd_character` **validates and computes**, but it doesn't **compose**.

- It computes the Hit Point gain (fixed or rolled), Armor Class, walking Speed, Hit Dice pools, saving
  throws, Focus and Wholeness of Body.
- It checks the multiclass gate, the ability-score budget, the subclass at class level 3, Fighting
  Styles, spell changes (`validate_srd_level_spell_changes`) and that existing grants are kept.
- It ends with its own confirmation, a `request_choice` with "Apply level-up" and "Keep current
  level", showing the computed HP, AC and Speed. Nothing is written until the player picks Apply.

It trusts the caller for the rest of the build: the list of new features, the proficiencies a
multiclass grants, and most class resource maxima (Rage, Bardic Inspiration, Channel Divinity,
Sorcery Points and others). SRD Lite holds those rules only as reference text, not as data, so today
only the GM can compose a complete build.

## Proposed authority split

Level-up works like the **action queue**, not like Equipment.

- **Equipment** is a direct panel action: every input to `prepare_srd_weapon_set` is something the
  player knows, so the panel calls it with no model turn.
- **The action queue** saves the player's intentions, and Sylvia carries them out through the
  declared controls when asked.
- **Level-up:** the player owns the choices, the GM composes the build, and the engine checks it and
  asks the player to confirm.

So we have two ways in, with one way through.

1. **From the panel.** The player makes the choices and presses **Ask Sylvia to level up**. That sends
   one player turn whose out-of-character part the app writes from the selections, for example:
   "Level up Wren to level 2: Bard 2; fixed Hit Points; new spell: Healing Word." The player sees it
   in the story as their own message. Sylvia applies exactly those choices with
   `level_up_srd_character`. The engine's confirmation card appears and the player picks Apply.
2. **From chat.** The player writes "put it in bard, take Healing Word". Sylvia applies those choices
   through the same operation, and the same confirmation card appears.

Either way, the player confirms in the engine's own card, which shows the computed HP, AC and Speed.
The GM never writes the level by itself.

**Why the panel doesn't apply the level with no model call.** A build composed in the panel would
pass validation with missing multiclass proficiencies and stale resource maxima, because the engine
doesn't check those. The result would look right but be wrong. A native apply needs SRD Lite's class
progressions as Ruleset data (12 classes × 20 levels of features and resources) plus an operation
that composes the build. I propose that as a 0.5 issue, not for 0.4.2. The panel and the guidance
below would carry over unchanged: only the step between the button and the confirmation card would
change.

**Not proposed:** a GM tool that writes chat choices back into the panel. The engine's confirmation
card already gives the player the confirm, and a new tool would change the tool list in every
recording.

## The panel

The panel lives on the Party panel's character card. It isn't a new docked surface, so the package's
`ui_surfaces` don't change.

### States

| State | When | What shows |
| --- | --- | --- |
| None | No earned level. | Nothing. |
| Earned | `advancement_target` is above the current level, or a queued starting level remains. | A "Level N earned" badge and a **Level up** button on the card. |
| Choosing | The player opened it. | Only the sections this level needs, each marked Needed or Done. |
| Ready | Every needed choice is made. | A summary, and **Ask Sylvia to level up** is enabled. |
| Waiting | Sent, and Sylvia is working. | The button is disabled, with "Sylvia is applying the level…". |
| Confirming | The engine's `srd-level-up` choice is pending. | "Confirm in the story": the existing card has Apply and Keep. |
| Applied | The "Level gained" result is committed. | The badge clears, or shows the next earned level, one level at a time. |
| Kept or refused | The player picked Keep, or the engine refused a choice. | The earned level stays. The selections stay, and a refusal shows the Ruleset's own reason. |
| Unavailable | Combat, no open turn, or the GM's turn is running. | The button is disabled, with the reason ("Finish combat before levelling up", from the Ruleset's precondition). |

Selections are a per-session draft in the page, like the Equipment drafts. They aren't campaign
state until they're sent.

### Sections, each shown only when the Ruleset says this level needs it

- **Class.** "Continue" (the next level in a class the character has) or a multiclass. Classes the
  character can't take are listed under a fold with the Ruleset's reason, such as "Needs Intelligence
  13".
- **Subclass.** Shown at the class level that grants one, with the Ruleset's options for that class.
- **Hit Points.** Fixed (the Ruleset's value, such as "+6 (5 + Con 1)") or Roll (such as "1d8 + 1").
  The engine does the roll, when it applies the level.
- **Ability Score Improvement or feat.** Shown only when the level has a feat slot. The +2/+1 picker
  is limited to the Ruleset's score cap. Feats come from the Ruleset's list, with Fighting Style feats
  only where allowed.
- **Fighting Style.** Shown at its granting levels, with the alternative cantrip option for Paladin
  and Ranger.
- **Spells.** New cantrips and spells, by count, from the class's list in the Lite catalogue up to the
  new maximum spell level. A swap is offered where the Ruleset allows replacements.
- **Other choices.** Feature choices this level grants, such as Expertise, Weapon Mastery or
  Metamagic. A feature the table doesn't cover yet is listed as "Sylvia will ask about this", and the
  guide allows one short question for it.

## Where the options come from

The options come from the Ruleset. None are written into the page.

- **The earned level:** the character's `advancement_target`, or its `initial_advancement_queue`,
  against its level. Both are already in the Party panel's data.
- **The options:** a new read-only SRD Lite program, `advancement_options`, in the runtime next to
  `initial_state_validation`. The app runs it with the same read-only executor as the character rules
  (`set`, `list_push`, `require`, `condition`, `for_each` and `table_lookup`). For one character it
  returns, per class:
  - eligible, or the reason it isn't;
  - the next class level;
  - the Hit Die and the fixed HP gain;
  - the subclass requirement and its options;
  - the ability budget and the feat slot;
  - the Fighting Style requirement;
  - the spell counts, replacements and eligible lists;
  - the feature choices.
- **The data behind it:** the level gates written inline in `level_up_srd_character` (feat levels,
  subclass level, Fighting Style levels) move into a shared definitions table,
  `srd_advancement_class_levels`, and both the program and the operation read it. A small table,
  `srd_advancement_feature_choices`, lists the choice-bearing features. Spells come from the existing
  `definitions.spell_grants` (each source's counts, replacements and maximum level per class level)
  and `definitions.spell_casting` (each spell's classes and level), and the multiclass gate from
  `srd_advancement_primary_abilities`.
- **The app** runs the program only for player characters with an earned, unapplied level, and adds
  the result to that character's Party data as `advancement`. With no earned level the field is left
  out, so most panel projections don't change.

## GM guidance

`gm_texts.json` doesn't change. The system prompt's OOC rule already covers this, and the fix belongs
in the SRD Lite guide, which is what told the GM to ask.

In `rulesets/srd-lite/prompts/gm-operating-guide.md`, this sentence is replaced:

> An earned award is not an applied level. Read the retained class, subclass, feat and spell
> references for the next class level and resolve the player's choices before using
> `level_up_srd_character`.

with:

> An earned award is not an applied level. When it fits, let the growth show in the fiction; the
> player makes the level's choices in the Level Up panel or tells you them. Don't list the options or
> ask for them out of character. When the player gives their choices, read the retained class,
> subclass, feat and spell references for the next class level and apply exactly those choices with
> `level_up_srd_character`. If a choice the level needs is still missing, ask for only that choice, in
> one line.

The award card's "Next step" text changes from "Resolve and confirm any earned level-up choices" to
"Choose the new level in the Level Up panel".

Not changed: the starting-level preparation prompt (`model_decision_boundary.preparation`), "Ask for
unresolved choices…". Asking is right before the adventure begins, and the panel serves queued
starting levels too.

## What changes where

| Area | Change |
| --- | --- |
| Ruleset (`rulesets/srd-lite`) | The `advancement_options` program; the shared `srd_advancement_class_levels` and `srd_advancement_feature_choices` definitions; `level_up_srd_character` reads the shared table (no behaviour change, guarded by the existing level-up scenarios); the guide paragraph; the award card text; then `cargo xtask srd-lite record`, `inventory` and `check`. |
| Domain (`sylvia-domain`) | Admit the optional `advancement_options` runtime section beside `initial_state_validation`. |
| Engine (`sylvia-engine`) | None expected: the read-only executor is reused. |
| App (`sylvia-app`) | Run the program (as `character_rules.rs` does) and add `advancement` to the Party data for earned levels; carry its availability (combat, open turn, writer). |
| Owner (`sylvia-owner`) | None expected: the panel's request is an ordinary player turn through `submit_session_input`. |
| Agent (`sylvia-agent`) | None: `gm_texts.json` is unchanged. |
| Web UI (`src-tauri/frontend`) | The badge and Level Up section in `panel-cards.js`, its wiring in `game-panels.js`, a `submitInput` option for the app-written out-of-character text in `play-loop.js`, styles in `app.css`, and the same section on the mobile web UI. |

## Package version

**No version bump.** SRD Lite 0.3.33 hasn't shipped (0.4.1 shipped 0.3.29), and during the 0.4.2
window it has been changed in place several times (5f803b26, 832f2bcd, 633e190b, c74a8bfe). I'll
regenerate the record with `cargo xtask srd-lite record`, without `version` or `rebind`. The bundled
Plans pin the version, so they don't change.

The cost is that the content hash moves. Any content change does that, even a guide sentence. Before
merging I'll check how a campaign started on an earlier 0.4.2 test build behaves after the in-place
change, the same as for the earlier in-place changes.

## Recordings

These counts are from a grep of `crates/sylvia-compare/recordings`. The sessions part will give the
exact list.

- **The SRD Lite content hash:** 53 of the 101 recordings on each platform carry it. Any SRD Lite
  change moves all 53, for the hash alone.
- **The guide paragraph:** 19 on each platform. All 19 are already among the 53.
- **The `advancement` Party field:** only recordings that reach an earned, unapplied level. Expect a
  few beyond the 53, such as campaign-progress and panel-receipts.
- **`gm_texts.json`:** unchanged, so the 44 recordings that carry the system prompt move only where
  they're among the 53.

I'll fold this into the #1011 targeted re-record rather than re-recording on my own.

## Tests (in the PR)

- Owner scenario, **panel**: earned level 2 → the app-written request → the GM's scripted
  `level_up_srd_character` → the confirmation → Apply → level 2, with the HP gained.
- Owner scenario, **chat**: the same from a chat message.
- **An ineligible choice:** the program marks a multiclass ineligible with the Ruleset's reason, and
  the engine refuses the same choice if the GM tries it.
- **The multiclass gate:** Fighter (Strength or Dexterity 13) and an ordinary class (each primary
  ability 13, including the current class's).
- **Spells:** counts, the eligible list by class and maximum level, and a swap. The program's lists
  match what `validate_srd_level_spell_changes` accepts.
- **Browser:** the badge, the sections shown per level, a disabled ineligible class, Ready → the sent
  request, and the Confirming and Applied states, with screenshots.
