# An attack settled in two steps shows its result

- Part: SRD Lite
- Why: a spell attack that a Reaction could answer left two cards saying "awaiting defense", and none said
  whether it hit, against what, or for how much (#1699).
- Test: `a_ray_of_frost_settled_in_two_steps_shows_its_result` and the four scenarios after it in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

The settled attack's card gives the caster, hit or miss with the damage, the target's Armor Class and the roll.
Scorching Ray's rays are listed together, each settled hit with the Armor Class it was rolled against. The
slot is named on the first card only, so it doesn't look spent twice.

A card can't be rewritten later, so an open one now says something that stays true: "Attack total 24: a hit,
unless a Reaction changes it", "Casting: Begun", "Damage: Settled after the Smite choice", and "Reaction
offered" for an Opportunity Attack.
