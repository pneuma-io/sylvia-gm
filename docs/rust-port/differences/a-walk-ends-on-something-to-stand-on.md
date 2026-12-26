# A creature that can't fly or climb no longer walks up into the air

- Part: Playing
- Why: with a height typed beside the map, or in the Game Master's call, a creature on foot walked up a
  wall or into the open air and stayed there. One that walked off a ledge went on standing at the
  ledge's height.
- Test: `a_walk_ends_on_something_to_stand_on`,
  `a_click_off_an_upper_floor_is_called_a_fall_and_the_stairs_are_walked` and
  `a_walk_cut_short_past_an_edge_comes_down` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

A walk to a place higher than now, with nothing under it to stand on, is refused before the press
and in the Game Master's call: "There's nothing to stand on there at that height." The Game Master
is also told what lets it through: `undrawn_ground`, only for stairs, a slope or a ledge that the
story has already described and the map doesn't show.

A walk that ends past an edge comes down. The map's click means the place on the ground there: less
than 10 feet lower, the creature steps down at no cost; from 10 feet, it falls by the fall rule,
with a Reaction such as Feather Fall open first. The move's preview shows the drop in feet, and for
a fall also what it costs, such as "1d6 Bludgeoning damage, then Prone". A walk stopped on its way
past an edge comes down too.

A step no higher than a third of the creature's height, 2 feet for one 6 feet tall, is walked up: a click
on the step puts the creature on it. Drawn stairs are walked one step at a time. Anything higher has to
be climbed.

Nothing changes for a creature with a Fly Speed or a Climb Speed, one held up by a spell or a mount,
or one that stands on something the map never showed and walks on at the same height. Where the map
has no ground drawn, height 0 is the ground, and nobody falls: the creature steps down.

`read_srd_ground_below` in `rulesets/srd-lite/runtime/ruleset.yaml` says what holds a creature up at a
place. It only reads. `aim_srd_move_on_the_ground` gives a walk its height, and
`end_srd_move_on_the_ground` brings the creature down where it ends.
