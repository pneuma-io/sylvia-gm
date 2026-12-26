# A creature that is shoved back moves

- Part: Rulesets, packages and other content
- Why: the card said the shove worked, and the creature stayed where it was on the map.
- Test: `a_shove_back_moves_the_creature` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

An Unarmed Strike that shoves only wrote down that 5 feet of movement were due. Now the creature
moves 5 feet straight away on the Combat map, by the rule Thunderwave uses, and the card says
"Pushed 5 feet away", or "Held in place: something blocks the way". Off the map the Game Master
tells it, as before.
