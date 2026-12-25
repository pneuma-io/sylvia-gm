# A spell cast near the edge of the map stops at the edge

- Part: Rulesets, packages and other content; game engine
- Why: Web and Ice Storm were refused at a spot near the map's edge that the map itself let the player pick, although Fireball and the other round areas cast there (#1527). Flame Strike has the same check.
- Test: `srd_lite_scenarios` `a_spell_at_the_maps_edge_stops_there`, `a_floating_disk_at_the_maps_edge_has_to_fit`; `spatial_area_edges` `a_cylinder_may_reach_past_the_edge`, `the_area_drawn_for_a_spell_may_reach_past_the_edge`

- Web, Ice Storm, Flame Strike and a straight Wall of Fire cast at any spot in range on the map. The
  part of the area past the edge, or for Web and the wall above the map's ceiling, is left out.
- The map draws the area of a round one of these, where it left it out before.
- A ring of fire and Wall of Stone still have to fit. Their refusals say to choose a spot farther from
  the edge.
- Floating Disk still has to fit too, and its refusal now says so in the same words.
- In the engine, an area query takes an upright cylinder whose centre is on the map, as it already
  took a sphere, a cone and a prism. A cylinder saved in a scene still has to fit inside the map.
