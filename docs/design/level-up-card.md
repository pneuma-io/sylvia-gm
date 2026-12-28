# Level-up card (#1016)

Status: built. Daniel chose a card in the story over a panel, and approved the mockup. In 0.4.2 the
card's button sent the player's choices to Sylvia, who applied them. Since #1158 the button takes the
level itself, and the choices come from the Ruleset's declaration
([Character building](../reference/character-building.md)). This page describes the card as it is now.

## The problem

In a playtest, the Plan's milestone award ran (`award_srd_advancement`), and then the GM asked out of
character which class the next level should go in. The SRD Lite guide tells it to do that: "resolve
the player's choices before using `level_up_srd_character`". There is no player-facing way to make
those choices, so the GM runs a questionnaire.

## Who does what

- **The player** owns the choices and takes the level. The card asks each choice, says what the level
  gives, and applies it with one press.
- **The Ruleset** says what can be chosen (`character_building.advancement`) and holds the one action
  that takes a level (`advancement.action`, SRD Lite's `level_up_character`). It works the level out from
  the choices.
- **Sylvia** may propose a companion's level, or the player's when they give their choices in chat, with
  the same action. Every level she proposes waits for the player on the engine's choice card, with
  "Apply level-up" and "Keep current level". Its prompt says what the level brings:

  ```text
  Neri Vale reaches level 2 (Bard 2): +6 HP (15 total); Expertise, Jack of All Trades; new spell: Bane.
  ```

Nothing the card does is sent to Sylvia. Its result card is in the story, so her next turn knows the
level. Applying raises current Hit Points by the same gain as the maximum: a character at 4 of 9 who
gains 6 goes to 10 of 15.

## The card

### Placement

- The level-up card is an app card in the story, placed straight after the latest `Advancement
  earned` result card for that character. That's the same pattern as the campaign-completion card,
  which follows its closing message.
- There's one card per party member with an earned, unapplied level. The player's own come first.
  A companion's card is folded: it names the companion and the level, and opens when the player presses
  "Choose what levels 2 to 5 give Wren". Nothing about the level waits for Sylvia.
- A companion's open card lists every level waiting for them with the choices the Ruleset recommends
  (`recommended`), each pick by name and what each level gives. "Level up to 5" takes them one after
  the other with exactly those picks; if one is refused, the levels before it stay and the next card
  says why. If the game moved on and the choices changed, the card shows the new ones first and takes
  nothing. "Choose myself" gives the card the player's own character has. Three companions four levels
  behind take six presses: open and take, for each.
- A choice the Ruleset recommends nothing for is the player's. It is drawn on that level with "Choose
  this one yourself", and the rest of the level is filled in. The levels after it follow once it is
  made, so it adds no more than its own presses. The levels before it can be taken without it.
- An adventure that starts above the party's level opens when nobody in the party has a starting level
  left, companions included: the rules open no story before that. Until then the message box names
  whose are left. A starting level the rules can't give now holds nothing up: the adventure opens, and
  that character's card says why.
- If the award isn't in the loaded history (an older page, or an earned level from campaign
  preparation), the card sits at the end of the story.
- If the reader scrolls past an unsent card, a small "↑ Level 2 earned" pill at the top of the story
  jumps back to it.
- The Party panel doesn't change: no badge and no button.

### States

| State | When | What shows |
| --- | --- | --- |
| Open | The level is earned and not taken. | The choice sections, each marked Done or Needed. **Level up** is off until every needed choice is made. |
| Ready | Every choice is made. | What the level gives, with a range where a die is still to be rolled. **Level up** is on. |
| Recommended | A companion's card is open and the Ruleset recommends choices. | "Recommended choices" in the heading, each waiting level with its picks and what it gives, the choices left to the player, "Choose myself" and **Level up**. |
| Taking | The button was pressed. | "Taking the level…" |
| Taken | The level is saved. | The result card, titled "Level 2 reached", with a "New" row. If another level is due, a new card opens: one level at a time. |
| Refused | The rules refused the press, or the campaign changed under the card. | The reason, on the card. The choices are kept and nothing has changed. |
| Waiting | Something else closes the level, such as a fight. | The Ruleset's reason, and no choices. |
| Older rules | The campaign's rules have no level action. | A note that the level is due, with a button to the rules update. |

The answers are a per-session draft in the page, like the Equipment drafts. They aren't campaign state
until the level is taken. After each answer the page asks the owner for the card again
(`character_offer`), so no rule lives on the page.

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
  Metamagic.

### Look

The card is one family with the other story cards. It uses today's story tokens (`--bg-card`, a
1px border with a 3px left edge in `--intent`, the 8px radius, `--font-number` for numbers), which
are also #1015's tokens. Its whole look is one block in `app.css`, "The level-up card", whose custom
properties at the top restyle it, so it can follow #1015 once that lands.

### Wording

The page holds no rules vocabulary (the frontend's product rule). Every word the card shows for a
section, such as "Hit Points", "Fighting Style" or "New Bard spells", is a label of the Ruleset's
declaration. SRD Lite keeps its own in `srd_advancement_card_labels`.

## Where the options come from

The options come from the Ruleset's `character_building.advancement`. Its reference page says how a
card is made from it, when it shows, and what an author can set.

- `sylvia_app::character_building::Rules::card` gives the offer for the answers so far.
- `sylvia_app::authority::advancement` adds who it is for and what the level gives, from a run of the
  action on a copy. `level_up_offers` is each party member's card as it opens, sent with the story's
  history. `character_offer` is one card with its answers.
- The button is a direct player action with the source `{kind: "level_up"}` and the selection
  `{character, picks}`.
- "Choices to make" is the same card for what `character_building.between_levels` still asks a character
  outside a level. Its selection also carries `between_levels: true`, and a waiting level's card comes
  first.
- SRD Lite's tables are the `srd_advancement_*` definitions: one row per class and class level, the
  subclasses, the feats and the option sets. The spells come from `definitions.spell_grants` and the
  `srd_advancement_spell_*` tables.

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
