# A spell cast on yourself needs no target

- Part: Playing
- Why: Blur's card on the map was always refused with "Missing required parameter 'target_state'". The
  Game Master was refused too when it cast Blur, Shillelagh, Fire Shield, Commune, Contact Other Plane or
  Legend Lore without naming the caster as the target.
- Test: `a_spell_cast_on_yourself_needs_no_target` in `crates/sylvia-app/tests/first_spell_clock.rs` casts
  every such spell the Ruleset offers; `a_spell_cast_on_yourself_needs_nobody_named` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs` plays five of them.

A spell whose range is Self and that affects its caster is cast without naming anybody.
