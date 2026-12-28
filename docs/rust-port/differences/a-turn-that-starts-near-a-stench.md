# A turn that starts near a stench or a fear asks for its save

- Part: Rulesets, packages and other content
- Why: a Ghast's and a Hezrou's Stench, a Sea Hag's Vile Appearance and a Pit Fiend's Fear Aura touch whoever starts a turn
  near them, and the rules refused all four.
- Test: `a_turn_that_starts_near_a_stench_or_a_fear_asks_for_a_save` and `a_ghasts_stench_comes_each_turn_until_a_save` in
  `crates/sylvia-owner/tests/srd_lite_scenarios/creature_entries.rs`.

- On the Combat map the save comes by itself as the turn starts, from every creature of the fight that has such an entry and
  reaches the one whose turn it is. Its row is on the card of the turn that starts; a target the player can't see has none.
- What it brings ends at the start of the target's next turn. Where the book says so, a saved target is left alone by that
  creature for 24 hours.
- The Pit Fiend's touches only enemies, and not while it is Incapacitated. The Sea Hag's touches a Beast or a Humanoid that
  can see it.
- In a fight the Game Master can't call these entries. Outside one they are the Game Master's to call.
