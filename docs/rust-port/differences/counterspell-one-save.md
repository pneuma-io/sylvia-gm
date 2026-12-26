# Counterspell's target makes one save

- Part: SRD Lite
- Why: the caster of a spell answered with Counterspell made the Constitution save twice, and one failure
  lost the spell.
- Test: `a_players_counterspell_stops_a_spell` and the three plays after it in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

The step for Reaction spells in `finish_srd_retained_cast_tail` leaves Counterspell out: `cast_spell` has
resolved it by then. The card shows the save in its summary and doesn't repeat it under "Targets and
calculations".
