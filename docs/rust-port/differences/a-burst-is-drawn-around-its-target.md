# A spell that bursts around its target shows the burst before the cast

- Part: Playing
- Why: The map could only draw an area around a point or in a direction, and left Ice Knife to the Game Master.
- Test: `tests/frontend_spell_controls.test.cjs` "a spell thrown at a creature that bursts around it previews the burst from the edge of its circle", `tests/frontend_character_sheet.test.cjs` "a spell whose offered cast lacks an input its cast requires is asked of the GM instead", and `ice_knife_from_the_map_spares_whoever_is_outside_its_ring` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`

When a Ruleset gives a creature-aimed spell an area, the map draws it around the chosen creature, from the edge of the
circle that creature controls. With a Ruleset that finds the creatures in Ice Knife's burst by itself, Ice Knife is
cast from the map; with an older one it stays with the Game Master (D221).
