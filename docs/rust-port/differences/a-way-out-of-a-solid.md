# A creature that overlaps something solid can walk out of it

- Part: Playing
- Why: a creature that overlapped a wall, a chest or a lever by any amount could not move at all, over
  open floor either, and nothing said what held it: "The rules can't find a way there."
- Test: `a_creature_stuck_in_something_solid_walks_out_of_it` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`, and `crates/sylvia-engine/tests/spatial_way_out.rs`.

A solid thing that a body already overlaps no longer blocks a leg on which the overlap grows at no
point: away from it, or along it. It still blocks a leg that leads deeper in or through. A body whose
middle is inside comes out on the nearest side only, and of sides equally near always on the same one,
so nobody ends up beyond a wall. Each solid thing is judged alone, and those the body doesn't overlap
block as before. A body over the edge of the map may come back. A fight saved with a creature in such a
place goes on without a change to what is saved.

The refusal of a move that something solid stops now names it, "In the way: Lever. Choose another
spot.", when the player's map shows it, and says so when the place is past the edge of the map. For
anything the player's map doesn't show, the words are the ones for a place with no way to it, and the map
offers the move as over open floor.
