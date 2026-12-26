# A caster isn't caught by their own Thunderwave

- Part: Playing
- Why: a Bard cast Thunderwave at two enemies and took its damage too (#1517). The area starts at the caster's body. Turned anywhere but straight along the grid or exactly along a diagonal, it still cut across a corner of that body.
- Test: `an_area_that_starts_at_its_caster_leaves_her_out` (`crates/sylvia-owner/tests/srd_lite_scenarios.rs`)

A Cone, Line or Cube that starts at a creature leaves that creature out, in every direction, unless the
cast says that it is included. That covers Thunderwave, Burning Hands, Cone of Cold, Lightning Bolt,
Fear, Dragon's Breath, and the breath of a summoned dragon. Sunbeam has its own copy of the rule, with the
same fix; SRD Lite can't cast it yet.
