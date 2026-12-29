# Innate Sorcery changes the spells cast while it lasts

- Part: Playing
- Why: the Sorcerer's feature was a button that sent a sentence, and no rule read it.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (the `innate_sorcery` plays of
  `plays/sorcerer.json` and `plays/beside_the_book.json`), and `sylvia-owner/tests/srd_lite_scenarios.rs`
  (`a_true_strike_has_the_advantage_of_innate_sorcery`).

As a Bonus Action, twice before each Long Rest, a Sorcerer's own spells have a spell save DC 1
higher and Advantage on their attack rolls for 1 minute. That counts for every attack roll of the
spell: each ray, each leap, and the weapon attack True Strike makes. A spell from another class, a
feat or a species isn't changed, and neither is any other weapon attack.

The spell's card says what gave it: "Advantage from" and "Save DC raised by". A spell with several
attack rolls still refuses an Advantage the Game Master names for all of them at once.

A spell that goes on asking for saves keeps the save DC it was cast with; the book would lower it by
1 when the minute ends.
