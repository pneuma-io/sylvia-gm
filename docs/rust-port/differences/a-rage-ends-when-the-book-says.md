# A Rage ends when the book says it does

- Part: Rulesets, packages and other content
- Why: a Barbarian who was Stunned, Paralyzed or put to sleep kept raging, and a Rage could be
  extended for ever (#1572).
- Test: `sylvia-owner/tests/srd_lite_scenarios.rs` (`a_rage_ends_after_ten_minutes_however_often_it_is_extended`) and
  `srd_lite_features/cases.rs` (the plays `barbarian.rage/stunned`, `rage/put-to-sleep` and
  `superior_defense/put-to-sleep`).

In SRD Lite a Rage ends as soon as the Barbarian is Incapacitated, whatever caused it, and after 10
minutes however often it was extended. The card of the Barbarian's next turn says "Rage ended" and why.
A Monk's Superior Defense ends for every cause of Incapacitated too, sleep among them.
Intimidating Presence, which makes enemies save, extends a Rage as an attack does.
