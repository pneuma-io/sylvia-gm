# A walk away that starts a fight can be finished in the same reply

- Part: Playing
- Why: when a player's words started a fight and walked their character out of an enemy's reach, the
  Game Master was not offered the operations that settle the enemy's Opportunity Attack. The reply
  could stop halfway through the move.
- Test: `a_players_move_is_attacked_and_finished` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`, and the scenarios beside it.

After a fight starts, or after an Action Surge, with the player's action still to be carried out, the
Game Master is offered only the operations that carry that action out. A decision the Ruleset
requires before play goes on is now offered with them. This is by the behaviour the Ruleset declares
(`required_ruleset_decision`), so it holds for any Ruleset.

The code is `prepare_provider_round` in `crates/sylvia-agent/src/provider_turn/round.rs`.
