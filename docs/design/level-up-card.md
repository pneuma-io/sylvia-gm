# Level-up card (#1016)

Status: built, and carried into the 0.5.0 integration (`release-050/integration`). Daniel chose a
card in the story over a panel, accepted the authority split and approved the mockup.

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
  level". Nothing is written until the player picks Apply. The prompt says what the level brings in
  plain words, built from the level row's features and the new spells, for example:

  ```text
  Neri Vale reaches level 2 (Bard 2): +6 HP (15 total); Expertise, Jack of All Trades; new spell: Bane.
  ```

- Applying raises current Hit Points by the same gain as the maximum (a character at 4 of 9 who gains
  6 goes to 10 of 15), when the character has a current HP value.

It trusts the caller for the rest of the build: the list of new features, the proficiencies a
multiclass grants, and most class resource maxima. SRD Lite holds those rules only as reference text,
so today only the GM can compose a complete build. A native apply, with the class progressions as
Ruleset data, is #1017 (0.5).

## Authority split (accepted)

Level-up works like the **action queue**: the player owns the choices, the GM composes the build, and
the engine checks it and asks the player to confirm. Equipment is different: every input to
`prepare_srd_weapon_set` is something the player knows, so it's a direct action.

So we have two ways in, with one way through.

1. **From the card.** The player makes the choices in the level-up card and presses **Send to
   Sylvia**. The page sends the selections as `level_up_choice` with an otherwise empty player
   turn. The app checks them against the same offers the card showed and writes the turn's
   out-of-character part from them, for example:

   ```text
   Level-up choices for Neri Vale, character level 2:
   - Class: Bard 2
   - Hit points: the fixed 5 plus Constitution modifier
   - Expertise: Performance, Persuasion
   - Bard spells: new spells Bane
   Apply exactly these choices for this level.
   ```

   The page never writes the text, so a changed page can't send Sylvia anything but checked
   choices. A choice the offers don't allow (a locked class, a spell not on the card, a missing pick,
   a card from before the level was applied) is refused before the turn starts, with the reason. The
   text is shown in the story as the player's own OOC message. Sylvia applies exactly those choices with `level_up_srd_character`, the engine's
   confirmation card appears, and the player picks Apply.
2. **From chat.** The player writes "put it in bard, take Healing Word". Sylvia applies those choices
   through the same operation, and the same confirmation card appears.

No GM tool writes into the card. The confirmation card is where the player confirms.

When the player answers the confirmation, the call and its result are also added to the story of
the session that asked, so the GM's next turn sees the level as applied without a fresh read.

## The card

### Placement

- The level-up card is an app card in the story, placed straight after the latest `Advancement
  earned` result card for that character. That's the same pattern as the campaign-completion card,
  which follows its closing message.
- There's one card per player character with an earned, unapplied level. A whole-party award gives
  one card per player character. GM-controlled companions get none: Sylvia levels them.
- If the award isn't in the loaded history (an older page, or an earned level from campaign
  preparation), the card sits at the end of the story.
- If the reader scrolls past an unsent card, a small "↑ Level 2 earned" pill at the top of the story
  jumps back to it.
- The Party panel doesn't change: no badge and no button.

### States

| State | When | What shows |
| --- | --- | --- |
| Open | Earned and unapplied, and nothing sent yet. | The choice sections, each marked Done or Needed. **Send to Sylvia** is disabled until every needed choice is made. |
| Sent | The request turn exists and the level isn't applied yet. | A quiet marker, "✦ Wren's level 2 choices sent". The selections are kept in case they're needed again. |
| Confirming | The engine's `srd-level-up` choice is pending. | The engine's existing "Choice required" card, unchanged, with Apply level-up and Keep current level. |
| Applied | The level-up result is committed. | The result card stays in the story, titled "Level 2 reached" with a "New" row (the features and spells gained) and no HP method. If another level is earned, a new card opens: one level at a time. |
| Kept or refused | The player picked Keep, or the engine refused the GM's call. | The card opens again with its selections. A refusal shows the Ruleset's own reason. |
| Unavailable | Combat, no open turn, or the GM's turn is running. | The controls stay visible, and Send is disabled with the reason ("Finish combat before levelling up", from the Ruleset's precondition). |

The selections are a per-session draft in the page, like the Equipment drafts. They aren't campaign
state until they're sent.

### Sections, each shown only when the Ruleset says this level needs it

- **Class.** "Continue" (the next level in a class the character has) or a multiclass. Classes the
  character can't take are listed under a fold with the Ruleset's reason, such as "needs
  Intelligence 13".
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

### Look

The card is one family with the other story cards. It uses today's story tokens (`--bg-card`, a
1px border with a 3px left edge in `--intent`, the 8px radius, `--font-number` for numbers), which
are also #1015's tokens. Its whole look is one block in `app.css`, "The level-up card", whose custom
properties at the top restyle it, so it can follow #1015 once that lands.

### Wording

The page holds no rules vocabulary (the frontend's product rule). Every word the card shows for a
section, such as "Hit Points", "Fighting Style" or "New cantrips", comes from the offer's `labels`,
which SRD Lite defines in `srd_advancement_card_labels`, with `{name}`-style fields the page fills
in. The app writes the OOC request from the same labels.

## Where the options come from

The options come from the Ruleset. None are written into the page.

- **The earned level:** the character's `advancement_target`, or its `initial_advancement_queue`,
  against its level.
- **The options:** a new internal SRD Lite runtime tool, `read_srd_advancement_options`. It's like
  the other internal helpers, such as `validate_srd_level_spell_changes`. It isn't in the package's
  tool list, so the model never sees it and the tool listing doesn't change. It writes nothing. The
  Ruleset names it in its decision boundary, beside `preparation`:

  ```yaml
  advancement:
    options: read_srd_advancement_options
    intent: level_up_srd_character
    actor_parameter: character
    actor_state_parameter: character_state
  ```

  so the app holds no SRD tool names. The engine's schema check accepts exactly these four fields.
  The app runs the tool for each player character as an isolated dry run on a copy of the campaign
  state (`PackageMechanic::run`, the path the action guarantees use for their dry runs), with the
  character in both parameters (its profile and its mechanical state), and reads its result. It isn't a
  participant-artifact program, because adding a section there would change the participant schema
  hash that characters are bound to. For one character it returns, per class:
  - eligible, or the reason it isn't;
  - the next class level;
  - the Hit Die and the fixed HP gain;
  - the subclass requirement and its options;
  - the ability budget and the feat slot;
  - the Fighting Style requirement;
  - the spell counts, replacements and eligible lists;
  - the feature choices.
- **The data behind it:**
  - `srd_advancement_class_levels` is a shared table with one row per class and class level, holding
    the features gained, the feat slot and its ability budget, the subclass level, the Fighting
    Style grant and the level's feature choices (Expertise, Weapon Mastery, invocations and so on).
    `level_up_srd_character` reads it in place of the gates it writes inline today, so the program
    and the operation can't drift. It's shaped for #1017: that issue adds the features and resource
    maxima to the same rows rather than replacing the table.
  - `srd_advancement_subclasses`, `srd_advancement_feats` (with their prerequisites and ability
    increases) and `srd_advancement_option_sets` (the weapon, invocation, Metamagic and skill lists
    the choices draw from) hold the rest of the choices.
  - The spells come from the existing `definitions.spell_grants` (each source's counts, replacements
    and maximum level per class level), `srd_advancement_spell_sources` (which grant each class level
    uses, including choice-dependent ones such as Thaumaturge and Blessed Warrior) and
    `srd_advancement_spell_lists` (each class list by spell level, sorted by name).
  - The multiclass gate comes from `srd_advancement_primary_abilities`.
- **The app** runs the tool for player characters and keeps the ones with an earned, unapplied
  level (or one in a fight, shown with Send disabled). It returns them with the story's history
  read as `level_up_offers`: the character, the options, why the card is waiting, and the campaign
  revision. With no earned level the list is empty.
- **Older campaigns** keep their pinned rules, so their decision boundary has no `advancement` and
  they get no card. The app returns nothing, with no error. Levelling in chat works there as it does
  now. Once such a campaign takes a rules update that has it, the card appears.

## GM guidance

`gm_texts.json` doesn't change. The system prompt's OOC rule already covers this, and the fix belongs
in the SRD Lite guide, which is what told the GM to ask.

In `rulesets/srd-lite/prompts/gm-operating-guide.md`, this sentence is replaced:

> An earned award is not an applied level. Read the retained class, subclass, feat and spell
> references for the next class level and resolve the player's choices before using
> `level_up_srd_character`.

with:

> An earned award is not an applied level. When it fits, let the growth show in the fiction; the
> player makes the level's choices in the level-up card or tells you them. Don't list the options or
> ask for them out of character. When the player gives their choices, read the retained class,
> subclass, feat and spell references for the next class level and apply exactly those choices with
> `level_up_srd_character`. If a choice the level needs is still missing, ask for only that choice, in
> one line.

The award card's title is "Advancement earned" (`srd_advancement_card_labels.award_title`), and its
"Next step" changes from "Resolve and confirm any earned level-up choices" to
"Choose the new level in the level-up card below".

Not changed: the starting-level preparation prompt (`model_decision_boundary.preparation`), "Ask for
unresolved choices…". Asking is right before the adventure begins.

## What changes where

| Area | Change |
| --- | --- |
| Ruleset (`rulesets/srd-lite`) | The internal `read_srd_advancement_options` tool and its `advancement` entry in the decision boundary; the `srd_advancement_*` tables; `level_up_srd_character` reads the shared table (no behaviour change, guarded by the existing level-up scenarios); the guide paragraph; the award card text; then `cargo xtask srd-lite record`, `inventory`, `rebind` and `check`. |
| Domain (`sylvia-domain`) | None expected. |
| Engine (`sylvia-engine`) | The decision boundary's schema check accepts `advancement` (`options`, `intent`, `actor_parameter`, `actor_state_parameter`). |
| App (`sylvia-app`) | `authority::advancement`: run the boundary's options tool as an isolated dry run per player character and return `level_up_offers`; check a sent card against them and write its OOC text; skip campaigns whose rules don't declare it. |
| Owner (`sylvia-owner`) | `level_up_offers` in the session history read. `submit_session_input` takes `level_up_choice` (a DM session, idle, with no other input), as it takes `campaign_ending_choice`. |
| Agent (`sylvia-agent`) | The session loop asks the owner for the card's text and sends it as the turn's OOC part, and saves the choice on the player's message. The Builder scenario runner gains `level_up_choice`, `refused` and `resolve_choice` steps and the `level_up_offers` subject. `gm_texts.json` is unchanged. |
| Web UI (`src-tauri/frontend`) | The card, the markers and the jump pill in `session-render.js`; its draft state (`levelUpDrafts`) and wiring; `level_up_choice` on the session input in `play-loop.js` and `host-commands.js`; styles in `app.css`; the same card on the mobile web UI (one column under 560px). |
| Desktop host (`src-tauri/src`) | `submit_session_input` passes `level_up_choice` through to the owner. |

## Attack cards show the target's Armor Class

Shipping in the same SRD Lite edit, so it shares one recording refresh: every attack `result_card`
gets a summary row labelled `Target AC` with the target's AC as a bare number (`optional`, not
emphasised), which Story Display's renderer shows as "vs AC n" beside the roll.

- **Weapon:** `resolve_combat_attack`, `resolve_combat_attack_followup`, `complete_srd_character_attack`
  and `resume_srd_character_attack_hit` (the AC is saved with a paused hit, so a resumed hit shows it).
- **Monster:** `resolve_adjudicated_creature_attack`, `complete_srd_creature_attack` and
  `resume_srd_creature_attack_hit`. Find Steed's slam already had a `Target AC` row; it now points at
  the same effective AC, so there's one row.
- **Opportunity, unarmed and Monk strikes, beast forms:** `resolve_opportunity_attack`, the unarmed
  strikes (only when the d20 is an attack roll, not a grapple or shove save), `attack_srd_transformed_form`
  and `attack_srd_altered_natural_weapon`.
- **Pending attacks:** `complete_srd_pending_action` adds the row after its `Attack roll` row.
- **Spells:** single-target spell attacks add the row. Multi-beam spells keep "Attack roll · AC n" in
  each beam's dice row; a summary row per beam could pass the card's 16-row summary limit.

## Package version and rebind

The card first shipped in SRD Lite 0.3.34. In the 0.5.0 integration it is part of the combined
SRD Lite rules (0.3.36, b56566a0), which later versions carry forward; the integration binds the
bundled adventures, ready campaigns and saved sequel fixtures to each version with
`cargo xtask srd-lite record`, `inventory`, `rebind` and `check`. A campaign on an older version
takes the card through the bundled rules update.

Two things keep that update open to saved campaigns:

- **Result card labels.** The rules update refuses a version that removes a field an older card
  had, so the level-up result card keeps `title.labels` and an empty `details` list. The title is
  read from `context._level_up_outcome`: `apply` and `cancel` keep their older titles ("Level
  gained", "Level-up cancelled"), and the applied level's number gives "Level 2 reached" to "Level 20
  reached".
- **Saved sequels.** A rebind changes each Plan's content hash, so the sequel fixtures that name a
  source Plan are rebound with it.

`cargo xtask srd-lite` parses the runtime YAML before it records and stops with the file and line of
any error, so a quoting slip in a `value:` expression can't reach the package as an unexplained
admission failure.

## Recordings

The 0.5.0 recordings disposition attributes these differences to this work, per platform:

- **The guide paragraph:** 19 sessions.
- **`level_up_offers` on campaign replies:** 47 sessions, empty in every recorded reply.
- **The `Target AC` row:** 2 sessions.

The SRD Lite hash and Plan rebinds reach more sessions, together with the other rules changes in the
same versions. `gm_texts.json` is unchanged by this work.

## Tests (in the PR)

- Owner scenario, **card**: earned level 2 → the app-written request → the GM's scripted
  `level_up_srd_character` → the plain-words confirmation → Apply → level 2, with the HP gained and
  "Level 2 reached" in the story.
- **Current HP:** a wounded character's current HP rises by the gain.
- Owner scenario, **chat**: the same from a chat message.
- **An ineligible choice:** the tool marks a multiclass ineligible with the Ruleset's reason, and
  the engine refuses the same choice if the GM tries it.
- **The multiclass gate:** Fighter (Strength or Dexterity 13) and an ordinary class (each primary
  ability 13, including the current class's).
- **Spells:** counts, the eligible list by class and maximum level, and a swap. The tool's lists
  match what `validate_srd_level_spell_changes` accepts.
- **Agreement:** for each class at levels 1–20, the tool's feat, subclass and Fighting Style gates
  match what `level_up_srd_character` accepts.
- **Older rules:** a campaign pinned to rules without the tool gets no card and no error.
- **Browser:** the card placed after the award, the sections shown per level, a disabled ineligible
  class, Send → the OOC turn, the Sent, Confirming and Applied states, and the jump pill, with
  screenshots.
