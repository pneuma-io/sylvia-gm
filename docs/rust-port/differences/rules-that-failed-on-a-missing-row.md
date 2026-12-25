# Five things a player could do that ended in "report a Ruleset defect"

- Part: Playing
- Why: a rule read a saved table by a name the table didn't have yet, or was handed the same creature
  twice, and the whole action failed.
- Test: `a_guardian_strikes_the_second_creature_too`, `every_beam_can_go_at_one_adjacent_enemy`,
  `a_friend_rides_the_summoned_steed`, `a_resource_the_target_never_had_is_refused_in_words` and
  `a_sunburst_may_catch_nobody` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

- Guardian of Faith strikes every enemy that comes within 10 feet. After the first, the next creature's
  move was refused.
- Two or more beams of Eldritch Blast, or rays of Scorching Ray, can go at one enemy within 5 feet. The
  cast was refused.
- Whoever called an Otherworldly Steed can offer the ride to a friend: a fellow party character, unless
  their record says otherwise, or a creature recorded as friendly. Everyone but the caster failed.
  Anyone else is refused in words.
- Sunburst can be cast where nobody stands.
- Spending a resource somebody never had says so.
