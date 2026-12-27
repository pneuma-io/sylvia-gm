# Quickened Spell makes a cast take a Bonus Action

- Part: Playing
- Why: a Sorcerer could choose the Metamagic option, and no rule read it.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (the `metamagic/quickened` plays of
  `plays/sorcerer.json` and the `quickened_spell` plays of `plays/beside_the_book.json`).

A Sorcerer who chose Quickened Spell has a button for it on the character sheet. Pressing it in a
fight makes it ready: the next spell that takes an action takes the Bonus Action instead, and 2
Sorcery Points go as it is cast. Pressing it again takes it back. Left unused, it lapses with the
turn, and nothing is spent.

No other spell of level 1 or higher can be cast on that turn, before or after, free ones and Reactions
included. A spell that already takes a Bonus Action is refused while the option is ready.

A creature keeps the options chosen for its classes in `class_options`. A character saved without
the list has none, so nobody is offered the button until the level-up card writes it.
