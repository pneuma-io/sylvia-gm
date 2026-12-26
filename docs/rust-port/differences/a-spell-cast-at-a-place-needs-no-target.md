# A spell cast at a place needs no target

- Part: Playing
- Why: Zone of Truth and Arcane Eye were refused with "Missing required parameter 'target_state'"
  (#1405). They are cast at a place, so nobody had a creature to name.
- Test: `a_spell_cast_at_a_place_needs_no_target`
  (`crates/sylvia-owner/tests/srd_lite_scenarios.rs`).

Both are now cast with only their place. A spell that does need a creature still asks for one.
