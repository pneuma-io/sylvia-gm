# A Speed of 0 reads as 0 feet

- Part: Playing
- Why: a Grappled or Restrained creature can't move, and the map still showed its full Speed as feet to move.
- Test: "a creature whose Speed is 0 is told why, and one that has walked its Speed that none is left" in
  `tests/frontend_spell_controls.test.cjs`.

Where a Ruleset says the Speed of the creature whose turn it is is 0 (`active_actor_speed_zero` on the fight), the map
shows 0 feet to move, and Move says why: "Grappled: Speed is 0." Where the rules name no condition it says "Speed is
0." The movement it had is shown again once it is let go.
