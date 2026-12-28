# A running jump needs 10 feet really covered

- Part: Rulesets, packages and other content
- Why: standing up, crawling and Difficult Terrain cost extra movement, and that extra counted as the run-up
  of a jump, so a character could take a running jump after hardly moving.
- Test: `a_running_jump_needs_ten_feet_really_covered` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`

Only the feet a creature has covered this turn count, to a tenth of a foot. A refused running jump says so,
and that the jump can be made without a run-up instead.
