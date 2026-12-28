# Character building: a Ruleset author's reference

A Ruleset says, as data, which choices a new character or a new level asks for, and which of its
own tools turns the answers into the character. One path reads that declaration
(`sylvia_app::character_building::Rules`). The try-everything check builds characters through it,
the player's level-up card asks its choices from it, and one action takes the level, for the player
and for the Game Master. New Campaign's new characters and Builder are to move onto it; until each
does, it still works its own way.

The choices are offered from the declaration and the answers are checked against it. The
Ruleset's own tool applies them. No model assembles a character, and nothing in the path knows
your game's classes, features or tables.

This page covers the section `character_building` in the Ruleset's runtime. A `ruleset-source.yaml`
has the same section at its top level, copied to the runtime as it is; there the `apply` and `facts`
tools are `private_mechanics`, and the action that takes a level is a public one. The parser and its
findings are in `crates/sylvia-engine/src/ruleset/character_building.rs`. The path that offers,
checks and applies is `crates/sylvia-app/src/character_building.rs`. A made-up Ruleset that uses
every part is in `crates/sylvia-app/src/character_building_tests.rs`.

## The section

```yaml
character_building:
  participant_kind: wanderer          # the participant artifact kind the section builds
  creation:                           # optional
    facts: survey_new_wanderer        # optional
    choices: [...]
    apply: create_wanderer
  advancement:                        # optional
    level: state.rank                 # the character's level now
    maximum_level: '4'                # the highest level these rules allow
    requires:                         # every one must hold for a level to be offered
    - condition: state.marks >= definitions.ranks[next_level].price
      reason: 'Rank {next_level} needs more marks than this wanderer has ({state.marks}).'
    earned:                           # optional: what an award leaves on the character
    - set: {field: marks, value: 'state.marks + definitions.ranks[next_level].price'}
    facts: survey_wanderer            # optional
    choices: [...]
    apply: advance_wanderer
    action: take_rank                 # optional: the public tool that takes a level in play
    awarded_by: [award_marks]         # optional: the public tools whose result announces a level
  between_levels:                     # optional: choices open outside a level
    facts: survey_keepsakes
    choices: [...]
    apply: keep_keepsakes
    action: name_keepsakes            # optional: the public tool that records them in play
  derive:                             # optional: state computed after every apply
  - set: {field: max_vigor, value: '4 + character.data.attributes.grit * 2 + state.rank'}
  after_update: settle_wanderer       # optional: run on saved characters by a rules update
```

A package with this section lists `character_building.v1` in its `compatibility.requires`;
compiling a `ruleset-source.yaml` that has the section adds it. A Sylvia too old to read the
section then refuses the package when it is imported and names the feature. Without it that
Sylvia plays the Ruleset as if the section weren't there. The ruleset check reports a package
that leaves it out.

A Ruleset may declare creation, advancement or both, and `between_levels` beside them. Each one is a
**flow**: optional `facts`, then `choices`, then `apply`.

- **`level`, `maximum_level`** are expressions that give whole numbers. `possible` in the
  try-everything check counts every level from the starting one to `maximum_level`.
- **`requires`** are play gates, such as "the level has been earned" or "not during a fight".
  When one fails, the offer is closed and the player reads its `reason`. A reason is a template:
  `{path}` is filled from the same context as the condition.
- **`earned`** says what a character has once `next_level` is earned: a list of
  `{set: {field, value}, condition}`, worked out in order, each reading what the ones before it
  set. Your award tools still decide when that is, and write it themselves; this says the same thing for a
  path that has no Game Master, such as the try-everything check. A field it sets must be one a
  condition of `requires` reads, or the award could never open a level. Leave `earned` out when a
  level needs no award. [Content formats](content-formats.md#what-an-award-leaves-and-an-example-campaign)
  has a worked example.
- **`action`** and **`awarded_by`** put the level in the player's story. See
  [the action](#the-action-that-takes-a-level) and [the card](#the-level-up-card).
- **`facts`** names an internal tool with the apply tool's two parameters. It runs on a copy of
  the character that is thrown away, and what it `publish`es is read as `facts`. Put work here
  that an expression can't do, such as a loop over the character's lists. If it fails, the flow
  closes and the failure is reported as a Ruleset defect.
- **`derive`** fields are computed after every apply. When a saved character's value disagrees
  with what the rules computed before this level, the level still applies: a number keeps the
  saved value plus this level's difference, and anything else keeps the saved value. The
  disagreement is reported, and nothing saved is silently recomputed.

## Choices

```yaml
- id: oath                     # lower-case letters, digits and underscores; unique in its flow
  label: Oath                  # player words
  label_from: facts.oath_label # optional: the label as an expression, when the data words it
  pick: one                    # one | many | allocate | assign | text
  when: definitions.ranks[next_level].oath == true   # optional: the choice exists only then
  default: state.oath          # optional: the answer the player's card starts with
  recommended: definitions.advised.oaths   # optional: option ids, best first
  last_resort: definitions.advised.poor    # optional: taken when no recommended one is left
  options:
    from: definitions.oaths    # a list, or a mapping whose keys become the ids
    id: option.id              # optional; the default is the row's `id`, or the key
    label: option.name
    detail: option.summary     # optional: a line under the label
    aside: text(option.price)  # optional: a few characters at the option's edge
    requires:                  # optional: an unmet one makes the option unavailable
    - {condition: 'option.oath == pick.oath', reason: '{option.name} belongs to another oath.'}
    needs: option.builds_on    # optional, `many` only: the ids of the options it is picked with
  then:                        # optional: asked once this choice is answered
  - id: boon
    ...
```

| `pick` | The answer | Extra keys |
|---|---|---|
| `one` | one option id | |
| `many` | a list of distinct option ids; with a `min` of 0 it may be left out | `count: {min, max}` |
| `allocate` | `{option id: points}` | `points` (the exact total cost); per option `max`, and `cost` over `amount` (default: `amount`) |
| `assign` | `{option id: value}`, each value used once | `values` (the list to place) |
| `text` | the player's own words | `max_length` (at most 200), `into` (the sheet field it is copied to) |

**`default`** is for the player's card alone. The action never fills in an answer: a pick that isn't
given is missing. A default the choice can't take, such as an unavailable option, is left out, and
`null` means there is none.

Give a `default` only where one answer is the usual one and taking it loses nothing, such as Hit
Points by the fixed value. Never give one to a pick the character keeps, such as a feat, a skill, a
spell, a subclass or an ability: the button applies the level at once, so a pick that was already
made for the player is one they didn't make.

**`recommended`** lists option ids, best first, for a player who asks for the recommended choices. It
is an expression, so it can read a table by class, level or an earlier pick, and `null` recommends
nothing. `one`, `many` and `allocate` take it, except an `allocate` with a `cost`.

- The path takes the first ones the character can still have, as many as the choice needs, each with
  the options it `needs`. Points go on the first option until it is full, then on the next.
- When no more options are left than the choice needs, it takes them all without a list, and the card
  says they are the only ones left.
- A `default` stays as it is, and an optional choice is left out.
- When too few recommended options are left, it goes on to the ids in **`last_resort`** (`one` and
  `many` only). The card says "Nothing better is left" beside them. Put options there that you would
  not recommend but that beat an open choice, such as one the Game Master has to rule on.
- When those run out too, the choice stays open and the player answers it.

A list may name options a character has already or can't take yet: they are passed over. Make it long
enough that a level never runs out, and recommend only what your rules carry out by themselves.
Unlike a `default`, a lasting pick is right here, because the card shows all of them by name first.

A `text` answer is copied into the sheet and is never read by a rule.

**An option that builds on another in the same choice** names it in `needs`, which gives a list
of option ids or null. The two are then picked together: Riposte alone is refused with "Riposte
needs Parry too.", and when there is no room for both, or Parry isn't on offer, Riposte is
unavailable. Give null once the character has Parry already. `requires` can't say this, because an
option doesn't see the answer it is part of.

**A choice repeated over a list** is declared once and offered once per row, with
`each: {from, id}`:

```yaml
- id: gift
  label: Gift
  label_from: item.label
  pick: many
  each: {from: 'definitions.ranks[next_level].gifts', id: item.id}
  count: {min: item.choose, max: item.choose}
  options: {from: item.options, label: option.id}
```

- Every field of the choice reads its row as `item`.
- Each row's id must be text a choice id could be. Two rows may not share an id.
- The answer is a mapping from row id to that row's answer:
  `{"gift": {"tongue": ["river"], "knack": ["knots", "herbs"]}}`.
- `pick.gift` and `chosen.gift` are keyed by row id the same way.
- Findings name the row, as in `gift.knack`.
- A repeated choice can't be `text` and can't have `then`.

Use it wherever a table has as many choices as it has rows. Never copy one choice into fixed
slots.

## Expressions

Conditions and values are expressions in the runtime's language. They may read:

| Root | What it is |
|---|---|
| `character` | the participant: `{kind, schema_id, data}` |
| `state` | the character's live mechanical state |
| `campaign` | the campaign's `state` in the Ruleset's namespace; while a fight is on, `campaign.combat` is the fight |
| `facts` | what the flow's `facts` tool published |
| `next_level` | advancement: the level being taken |
| `pick`, `chosen` | earlier answers by choice id, and the option rows they picked |
| `option` | the option being offered (option fields only) |
| `amount` | `allocate`: the points given to an option (`cost` only) |
| `item` | the row of a repeated choice (`each` only) |
| `definitions`, `ruleset` | the Ruleset's definitions and config |

An expression can't build a mapping whose keys it computes. Shape the data so that a choice's
answer is already the value the apply tool needs. For example, an increase of 2 to one ability is
better as a `pick: one` than as an `allocate` that must come to 2 on a single option.

## The apply tool

`apply` names an internal tool of the Ruleset with exactly these parameters:

```yaml
advance_wanderer:
  parameters:
  - {name: character, resolve: participant}
  - {name: character_state, resolve: entity}
  effects: [...]
```

The engine also gives it `picks`, the checked answers by choice id, and `chosen`, the option rows
they picked. Don't declare those two; no caller supplies them. The tool writes the sheet
(`set_participant`) and the state (`set` on `character_state...`), and may `publish` a summary
for the card. Dice it rolls repeat for the same answers and seed. The package's version and hash
play no part in that seed.

After the tool runs, the path checks the result:

- **The sheet** must match the participant schema.
- **The state** must fit the state kind the participant artifact names in `entity_kind`, declared
  in the runtime's `state_kinds`. Only the top-level fields this level wrote are checked, each at
  every depth, as they are held: a field that may be left empty needs `null` among its types, and
  a required field may not be removed. Fields other tools wrote during play are left as they are,
  and so are the ones the engine keeps itself. **A participant that names no
  declared kind gets no state check**: its levels pass whatever they write, so name the kind.
  `entity_state_schema`, which is what creation and the player see, plays no part.

A result that fails either check is refused, and the character is unchanged.

## The action that takes a level

`advancement.action` names the public tool that takes a level in play. The Game Master calls it to
propose a companion's level, or with the choices a player gives in the story, and there is no other way
in: a level is always built from the choices. It has exactly these parameters, all required:

```yaml
take_rank:
  parameters:
  - {name: character, resolve: participant}
  - {name: character_state, resolve: entity}
  - {name: picks, type: object, description: 'The answer to each choice, by choice id.'}
  effects:
  - set: {field: _answer, value: "'take'"}
  - set: {field: _told, value: "''"}
  - for_each:
      collection: named
      as: _row
      do:
      - set: {field: _told, value: "_told + '; ' + _row.label + if(_row.nothing_left, ' has none', ': ' + _row.text)"}
  - condition: confirm
    on_true:
    - request_choice:
        choice_id: take-rank
        prompt: '{character.data.name} earns a rank{_told}.'   # Ash earns a rank; Oath: Warding oath.
        options:
        - {id: take, label: Take it}
        - {id: keep, label: Not yet}
      store_as: _answer
    on_false: []
  - condition: _answer == 'take'
    on_true:
    - call: advance_wanderer
      params: {character: '{_character_id}', character_state: '{_character_state_id}', picks: '{picks}', chosen: '{chosen}'}
    on_false: []
  - publish: {fields: {rank: character_state.rank}}
```

`picks` is the one input that may be a bare `type: object`: the engine checks what is in it against
the choices on offer.

- **Before the tool runs,** the engine checks the picks. Wrong or missing ones change nothing. The
  refusal says what is wrong, then lists every choice still open: its id, how many it takes, its
  options, and which answer opens it. A caller that sends `{}` can answer everything in its next call.
- **While it runs,** the tool has the checked `picks` and three more inputs the engine gives it, which
  you don't declare: `chosen`, `confirm` and `named`. `confirm` is true when the Game Master proposes a
  level, for a companion as for the character the player plays. Ask the player then: no level is taken
  without their word.
- **`named` is what that question says.** It has one row per choice, in the card's order, in the
  player's words, so the question can name everything the level does. The words come from the checked
  picks and your own labels, never from what the Game Master wrote. Each row has:
  - `choice`, the choice's id, and `label`, as the card shows it.
  - `options`, the ids of the options picked, and `text`, their names, as in "Stealth, Perception" or
    "Grit 3, Wits 1". For a written answer, `text` is the answer. It is empty when nothing was picked.
  - `more`, how many more the choice could have taken: above 0 when an optional choice is left open.
  - `nothing_left`, true when nothing on offer could answer it, so the level goes ahead without it.
- **After it,** the engine finishes the character as it does after every `apply`: text answers, `derive`,
  and the checks below. A saved value the rules compute differently is kept and told with the result,
  as the consequence `character_disagreement`. A tool that leaves the character as it was, because the
  player said not yet, finishes nothing.

The tool may do what any action does, such as a result card or a `log`. It must reach the apply tool
with `picks` and `chosen`.

## The level-up card

A Ruleset with an `action` gets a card in the player's story when anyone in the party has a level
due, a companion as much as a character the player plays. You write no card: it is drawn from the choices.

- **What it asks** is the offer, read again after every answer, so a `when`, a `then` or a count that
  reads `pick` takes effect at once. An answer whose choice or option is gone is dropped.
- **Where it shows** is under the last result of a tool in `awarded_by` for that character, or at the
  end of the story when there is none.
- **How far it goes** is in its heading when more than one level is earned, such as "Starting level 3 of
  5": the highest level for which the conditions that read what `earned` sets all hold.
- **Its button** names the level, applies it once and runs the `action` with the character and the picks, with `confirm` false. Nothing is
  sent to the Game Master.
- **What the level gives** shows once every answer is in: the `summary` and `details` rows of the
  action's own result card, from a run on a copy. A number that depends on a roll shows as its range.
  When the action would refuse, the card says its reason instead and the button stays off.
- **List everything the level changes in those rows.** The player presses one button and is not asked
  again. Comparing the sheet before and after is safer than writing each change down.
- **The button** says `Level up to 5`. When the first choice has an answer other than its `default`, it
  names that answer instead, such as `Level up to Navigator 1`.
- **A companion's card opens on the recommended choices** when the choices have `recommended` lists:
  every level waiting, each with what is picked and what it gives, and one button that takes them all.
  "Choose myself" beside it gives the card above. A Ruleset with no `recommended` list shows only that
  card. A choice the lists have no answer for is drawn on the same card for the player, and the levels
  after it follow once it is made.
- **When something other than the award closes the level,** such as a fight, the card shows that
  condition's `reason` and no choices. The path knows the award from the conditions of `requires` that
  read a field `earned` sets. While one of those fails there is no card.

A campaign on rules without an `action` has no card. The story then says that a level is due and
points to the rules update.

## Choices outside a level

`between_levels` asks a character for something no level is asking for: most often a choice your newer
rules have and an older version never asked about. Its `facts` tool says what is open for this
character now, and each choice's `when`, `each` or `count` reads that:

```yaml
between_levels:
  facts: survey_keepsakes             # publishes missing: how many keepsakes this wanderer has yet to name
  choices:
  - id: keepsake
    label: Keepsakes
    pick: many
    when: facts.missing > 0
    count: {min: '0', max: facts.missing}
    options: {from: definitions.keepsakes, label: option.name}
  apply: keep_keepsakes
  action: name_keepsakes
```

- **The player gets a card** for every party member with a choice on offer, their own character or a
  companion. It says "Choices to make" and stays folded at the end of the story. Nothing on it is filled
  in, no one has to answer it, and play goes on. While that character has a level to take, only the
  level's card shows.
- **Give `count` a `min` of `'0'`** when part of the answer is worth recording. The button works once
  anything is picked, and the card comes back for the rest.
- **When nothing is on offer** there is no card, and the action refuses.
- **A control that needs the answer first** can open the card: give its precondition
  [`opens: between_levels`](content-formats.md#who-has-a-control-and-where-its-choices-come-from).
- **The action** has the same three parameters as [the one that takes a level](#the-action-that-takes-a-level)
  and is held to the same rules, and the two flows can't share one. Declare it as a public tool like any
  other; only the card runs it. The Game Master is never offered it and can't call it, so it adds
  nothing to what the model is sent.
- **No `default`, `recommended` or `last_resort`** here: the ruleset check reports them. The player sees that
  nothing was picked for them. If your rules can work the answer out by themselves, don't ask for it.
- **An answer has to be on the character afterwards.** The engine asks the choices again once the action has
  run. If one that was answered is asked exactly as before, nothing is saved and the player reads that the
  rules have a mistake. So `facts` must count what the action saves.
- **A level's picks are checked the same way.** After a level the engine asks `between_levels` what is still open. If
  a choice there is new, or takes more than before the level, and still offers something the player picked for that
  level, the level isn't taken and the player reads that the rules have a mistake. The two choices are matched by
  their row's id, or by the choice's own id when neither has rows, so name them alike in both flows.

## After a rules update

A new version may keep something in another place than the one before it: one count becomes two, or a mark
becomes a number. `after_update` names an internal tool, with the apply tool's two parameters, that moves
what earlier versions saved. When a campaign takes the update, Sylvia runs it once for each character of
`participant_kind`, whoever made them.

```yaml
character_building:
  participant_kind: sailor
  after_update: settle_sailor
tools:
  settle_sailor:                      # version 1 only marked that a rope was borrowed
    parameters:
    - {name: character, resolve: participant}
    - {name: character_state, resolve: entity}
    effects:
    - condition: character_state.borrowed == true
      on_true:
      - set: {field: character_state.lent, value: '1'}
      - set: {field: character_state.borrowed, value: 'false'}
      on_false: []
```

- **It must change nothing the second time.** Every update runs it, and a campaign may skip versions or take
  many. Test for the old shape, as the condition does. Sylvia runs it again on its own result, and one that
  changes something more is a fault.
- **One tool for all earlier versions.** Keep each version's move in it for as long as a campaign may still
  come from that version.
- **A pick is never made here.** What the player should have chosen is asked, not filled in.
- **A fault leaves that character as it was**, whole, and the update goes on. The player reads the
  character's name under "Left as it is", that they play on as before, and that the Builder can fix the
  ruleset (for the rules Sylvia ships, to use Report a problem). A repaired version runs its step on that
  character again. Faults are a refusal, a value that couldn't be worked out, a sheet or a state field the
  rules don't allow, and a second run that changes something.
- **Nobody is passed over in silence.** A character the campaign saves no state for is named under "Left as
  it is" too. When this section can't be read at all, the update is refused, as nobody can tell whether it
  has a step.
- **Everything is saved together** with the new rules: an update that is cut off changes nobody.
- **The player reads one line**, "The new rules also bring these characters up to date", with the names of
  those whose values moved, before and after taking the update. It says nothing about what moved, so put what the player will notice in the version's
  `player_changes`.
- **Corrections come first.** The step reads a shipped character's corrected values (`corrections` in
  [content formats](content-formats.md)).

A Ruleset without creation or advancement may declare `after_update` alone.

## What refuses, and whose fault it is

`check` returns every problem that stops `apply`, and `apply` checks first. Nothing changes
unless every answer passes.

- **The player's answer is wrong:** `choice_missing`, `choice_unknown`, `answer_type`,
  `option_unknown`, `option_unavailable`, `option_needs`, `count_wrong`, `duplicate`, `allocation_total`,
  `allocation_over_max`, `assign_mismatch`, `text_invalid`. Each names the choice (and row),
  what was given and what is allowed, and its reason is in player words.
- **The Ruleset is at fault:** `checked_then_refused` (the apply tool refused answers that passed
  the check) and the `ruleset_` codes, such as `ruleset_expression`, `ruleset_facts`,
  `ruleset_level`, `ruleset_award` (an award that couldn't be worked out),
  `ruleset_result_schema`, `ruleset_unwritable` and `ruleset_derive`.
- **Played by someone else:** when the Ruleset is at fault on a card, the player reads "These rules have a
  mistake, so this level can't be taken.", or "so this can't be chosen now" outside a level. The rule that failed goes to the owner's private mechanics records as
  `level_card_rule_failed`: the package, the action, the `ruleset_` code, the choice and the declaration's path.
- **The action couldn't work a value out,** or saved nothing of a pick: both flows refuse the whole answer, with
  the same words, and the private record is `value_not_worked_out`: the rule, the value and the reason.
- **Reported, never refusing:** a label or reason that can't be written (`ruleset_label`,
  `ruleset_reason_placeholder`), a `default`, `recommended` or `last_resort` that can't be read (`ruleset_default`,
  `ruleset_recommended`), and `choice_unanswerable`. The latter is a choice none of whose
  options could be taken, such as every one already known, or an `assign` whose `values` don't
  match its options in number. The level goes ahead without it; a `many` is still shown, with nothing
  left on its list. If the apply tool can't do without that pick, the level is
  `checked_then_refused`, which counts against the Ruleset.
- **Too few options left for a `many`:** when fewer can be taken than its `min`, it asks for the ones
  there are, and `asks` in the offer holds the `min`. The apply tool must take the shorter answer. Give the
  rest later by counting what the character has against what the level's table gives, not by adding up levels.
- **An expression that fails stops the tool** and is named in the reason, such as
  `definitions.oaths[character_state.vow]` when `oaths` has no such key. Read a table that doesn't list
  every key under a `condition`: `character_state.vow in definitions.oaths`.

## What the ruleset check holds you to

`cargo xtask ruleset check` and Builder read the section and report each mistake with its path
and what to change:

| Code | The mistake |
|---|---|
| `character_building_feature` | the package has the section and doesn't require `character_building.v1` |
| `character_building_unknown_key` | a key the format doesn't know |
| `character_building_field` | a required key missing or of the wrong type |
| `character_building_shape` | a key that doesn't fit the pick |
| `character_building_pick` | a `pick` the format doesn't know |
| `character_building_choice_id` | an id that isn't one, or is used twice in a flow |
| `character_building_expression_invalid` | an expression that doesn't parse |
| `character_building_expression_root` | an expression reading a root not listed above, or `option`/`item` where there is none |
| `character_building_apply_tool` | an `apply`, `facts` or `after_update` tool that is missing, isn't internal, or has the wrong parameters |
| `character_building_action` | an `action` that is missing, isn't public, takes other inputs than the character and the picks, or never calls the apply tool with the checked answers |
| `character_building_award_tool` | a tool in `awarded_by` that isn't declared |
| `character_building_literal_id` | the apply tool or the declaration compares an answer or a row with a written-in id, such as `picks.path == 'warrior'`, instead of reading the option's data |
| `award_unread` | `earned` sets a field that no condition of `requires` reads |
| `character_building_empty` | a flow with nothing to do |

The literal-id rule follows `defer`, triggers and initiative blocks in the apply tool. Give an
option the data its consequences need, and have the tool read `chosen`.

## A Ruleset unlike SRD Lite

The format names no classes, abilities, hit points or spell lists. What a Ruleset declares is
entirely its own.

- **No choices at all.** A creation flow may have an empty `choices` list. Its apply tool then
  makes the character from the campaign and the definitions alone, as a game whose seats need no
  build does.
- **Levels that grant nothing.** A level with no choices still goes through `apply`, which
  advances `level`.
- **Bought, not earned.** `requires` can read any resource, such as marks, coins or favours.
  The apply tool spends it.
- **Choices that take something away.** Options may come from the character's own state, such as
  a burden to set down. The tool removes what was picked.
- **One choice depending on another.** Use `then`, or option `requires` that read `pick`.
- **Tables of different sizes.** Repeat the choice over the table's rows with `each`.

## In the try-everything check

The check builds every character up every level these rules allow, drawing each pick from the
offer with a seed. Each level is classed under its failure names. It earns each level with
`earned`, in the campaign your state schema's `example` describes. See
`crates/sylvia-owner/tests/try_everything/levels.rs`.
