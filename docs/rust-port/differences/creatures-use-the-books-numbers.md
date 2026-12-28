# A creature fights with its stat block's numbers, reach and sight

- Part: Rulesets, packages and other content
- Why: a creature with a stat block attacked with the to-hit, damage dice, damage type and reach the
  Game Master sent, and an ability reached whoever the Game Master named, whatever the Combat map showed.
- Test: `a_book_attack_has_the_books_own_numbers`,
  `an_entry_reaches_only_as_far_as_the_book_says_and_only_what_it_sees`,
  `a_breath_with_names_burns_what_stands_in_it`, `without_a_map_the_game_master_is_reminded_of_the_burst`
  and the others in `crates/sylvia-owner/tests/srd_lite_scenarios/creature_entries.rs`.

- An attack that is an entry of the creature's stat block takes its to-hit, damage dice, damage type and
  reach from the entry, on its own turn and for an Opportunity Attack. When the numbers sent were
  others, the Game Master gets one private line. An entry changed in the creature's own record keeps
  the record's numbers. An attack that isn't in the stat block works as it did. "bite" finds "Bite";
  a name that could be several entries is refused with the list of them.
- An ability that names one creature is refused when the Combat map shows it out of range, or out of
  sight where the entry says it must be seen. The refusal gives both distances.
- In a cone, line, sphere or emanation the map decides who is touched, also when the Game Master gave
  names. A cone or line without a direction goes toward the first creature named.
- An ability that touches only enemies leaves out an ally when the map doesn't show the side of one of
  the two: it asks who is fighting whom, as Pack Tactics does.
- The Game Master is told, never the player: which of a prepared creature's entries the rules can't
  carry out, which part of an entry was left out when it is used, and, where the rules can't carry it
  out themselves, that an entry happens now that the creature has died.
