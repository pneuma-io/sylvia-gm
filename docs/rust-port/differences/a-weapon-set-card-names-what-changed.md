# The card of a weapon change names the set and its weapons

- Part: Rulesets, packages and other content
- Why: after putting a weapon in the Ranged set, the card said only "Active set: Melee".
- Test: `srd_lite_scenarios` `the_card_names_the_weapon_set_that_changed`

The card has a row for the set that changed, such as "Ranged set: Dagger" or "Melee set: Quarterstaff,
both hands", and under it the set in hand. Switching to a set names its weapons the same way.
