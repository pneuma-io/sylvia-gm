# Two tools are offered to the Game Master only when their spell is in play

- Part: Rulesets, packages and other content
- Why: the tool that records a Planar Ally's patron and the one that records an Instant Summons gem
  were offered on every turn of every SRD Lite campaign, though SRD Lite doesn't let anyone cast
  either spell yet.
- Test: `a_spells_own_tool_is_offered_with_its_spell` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

`record_srd_planar_patron` and `record_srd_spell_material_object` now name their spell in
`x-sylvia-gm-exposure`, as the other tools of one spell do. Each is offered while someone in the
campaign has its spell or the campaign records that spell. Their offer conditions
(`state_predicates`) are as before: none. Both record a fact from before the spell is cast,
and both refuse while a cast is open, so a cast that is already open never waits for either.
