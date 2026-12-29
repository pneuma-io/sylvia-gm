# A Reaction an enemy could take is no card

- Part: Rulesets, packages and other content
- Why: walking out of an enemy's reach showed a "Movement Reaction decision" card before it struck, and one
  that said the Reaction was declined when it didn't. Both told the player what the enemy could do.
- Test: `an_enemys_reaction_is_no_card_of_its_own`, `a_players_character_is_offered_the_reaction` and
  `an_unseen_creatures_opportunity_attack_has_only_its_outcome_and_damage` in
  `crates/sylvia-owner/tests/srd_lite_scenarios/attack_cards.rs`;
  `a_move_two_wolves_could_stop_has_its_card_once_it_is_made`,
  `each_part_of_a_move_stopped_twice_has_its_own_card` and `the_card_of_a_move_called_off_says_she_stops_here` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`

An enemy that strikes has one card, the attack with its result. An enemy that doesn't has none, and the Game
Master is told not to say that it could have. A player asked about their own character's Reaction reads
"Opportunity Attack available", as when the Game Master offers it directly.

The rest of the move had a card titled "Saved movement completion". It now has the card any move has: the
creature, the distance and the movement spent, or why it stopped. A move that is stopped twice has a card for
each part, with how far that part went.

A queue that waits for such a Reaction no longer names the step. The page already said that the GM settles a
rules decision first.
