# A Champion's attacks are Critical Hits on a 19, and later an 18

- Part: Playing
- Why: Improved Critical and Superior Critical were on the character sheet and did nothing.
- Test: `sylvia-owner/tests/srd_lite_scenarios` `plays_the_book::fighter` (`improved_critical`,
  `superior_critical`).

A Champion Fighter's hit with a weapon or an Unarmed Strike is a Critical Hit when the d20 shows 19 or
20, and from level 15 when it shows 18, 19 or 20. A 19 that misses the target's Armor Class still misses.
Spell attacks need a 20, as before.
