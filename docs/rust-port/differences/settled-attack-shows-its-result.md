# An attack settled in two steps shows its result

- Part: SRD Lite
- Why: a spell attack that a Reaction could answer left two cards saying "awaiting defense", and none said
  whether it hit, against what, or for how much (#1699).
- Test: `a_ray_of_frost_settled_in_steps_shows_its_result` and the four scenarios after it in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

There is one card for the whole attack, shown once it is settled: the caster, the slot spent, hit or miss with
the damage, the target's Armor Class and the roll. Scorching Ray's rays are on it together, each settled hit
with the Armor Class it was rolled against.

The steps before it show no card: beginning the cast, an attack left open, a weapon hit waiting for a Smite,
Chromatic Orb's leap being chosen, and an Opportunity Attack being offered. An open card can't be rewritten
later, and it told the player that somebody has a Reaction ready.
