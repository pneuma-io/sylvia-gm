# A wall that stands on the ground blocks sight

- Part: Playing
- Why: sight was drawn along the ground, from feet to feet, and a wall whose foot is on that line didn't
  count. Misty Step went through a 20-foot wall, and a creature behind one still made its Opportunity
  Attack.
- Test: `misty_step_stops_at_a_wall_that_stands_on_the_ground` and
  `a_wall_that_stands_on_the_ground_stops_an_opportunity_attack`
  (`crates/sylvia-owner/tests/srd_lite_scenarios.rs`)

A wall or a round tower that stands on the ground now blocks sight of a spot or a creature behind it, if it
is at least as tall as whoever looks, or as the creature looked at if that one is taller. A crate or a low
fence still hides nobody.
