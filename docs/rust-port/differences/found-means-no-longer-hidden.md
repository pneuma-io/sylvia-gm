# A hidden creature that is found is no longer hidden

- Part: Rulesets, packages and other content
- Why: an enemy's Search could beat the hider's total, and the hider stayed hidden and Invisible.
- Test: `an_enemy_that_finds_a_hidden_creature_ends_its_hiding`, `a_search_must_beat_the_hiders_own_total`,
  `a_player_finds_a_hidden_enemy`, `a_players_failed_search_gives_nothing_away`,
  `being_found_leaves_an_earlier_invisibility_spell` and `being_found_leaves_a_later_invisibility_spell` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

SRD 5.2.1 ends the hiding when an enemy finds you. The Search action (`search_srd_action`) only
wrote down what the searcher knew. Now a Search that succeeds against a hidden creature ends its
hiding, and the card says who was found. A failed Search, or one by a fellow character or a
recorded ally, changes nothing.

The card of a player's character's failed Search shows no DC, whether or not anybody is hidden: for a
hidden creature the DC is its own Stealth total, which would tell the player that it is there.

Being found ends the hiding and nothing else. A creature that a spell also keeps Invisible, or that was
Invisible before it hid, stays so; before, it lost Invisible until the turn ended. A spell cast on a
hidden creature no longer takes the hiding's Invisible for the creature's own, which would have left it
Invisible after both were over. The creature's state has a new field for this, `invisible_before_hiding`.
