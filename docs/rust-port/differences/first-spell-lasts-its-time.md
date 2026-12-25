# A campaign's first Hex or Hunter's Mark lasts as long as the spell says

- Part: Rulesets, packages and other content
- Why: SRD Lite's clock has no value until something starts it, and these spells read it first. Their end time was saved as the rule's own text, so the spell never added its damage and ended with the caster's turn.
- Test: `first_spell_clock` `a_campaigns_first_spell_has_an_end_time`; `srd_lite_scenarios` `a_first_hex_lasts_its_hour`, `a_first_hunters_mark_lasts_its_hour`

Every cast starts the clock now (`cast_spell`), whichever spell it is.

A campaign saved by 0.4.2 in the middle of that first turn loads on the new rules and plays on. The
spell already cast adds no damage and ends with the turn, as it does in 0.4.2; its slot is spent. The
next one adds its damage and lasts its full time
(`a_first_hex_saved_by_0_4_2_ends_with_its_turn_and_the_next_one_lasts`).
