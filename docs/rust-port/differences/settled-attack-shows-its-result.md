# An attack settled in two steps shows its result

- Part: Playing
- Why: a spell attack that a Reaction could answer left two cards saying "awaiting defense", and none said
  whether it hit, against what, or for how much (#1699).
- Test: `a_ray_of_frost_settled_in_steps_shows_its_result` and the twelve scenarios after it in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

There is one card for the whole attack, shown once it is settled: the caster, the slot spent, hit or miss with
the damage, the target's Armor Class and the roll. Scorching Ray's rays are on it together, each settled hit
with the Armor Class it was rolled against. When two of Chromatic Orb's dice match, its card says that it can
leap.

The cards of an attack settled this way, "Smite choice" among them, have the target's Armor Class only when the
player can see the target. When they can't, the Game Master is told the number and the player is not.

The steps before it show no card: beginning the cast and an attack left open. An open card can't be rewritten
later, and it told the player that somebody has a Reaction ready. The Game Master is told the open attack's
total and Armor Class, and to ask the player when the Reaction is theirs.

What is the player's own to decide keeps its card: "Smite choice" for their own character's hit, and
"Opportunity Attack available" for their own character. Another creature's shows no card.
