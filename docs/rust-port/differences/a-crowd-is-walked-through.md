# A creature gets through a crowd or over stacked terrain, or is told plainly that it can't

- Part: Playing
- Why: walking past several creatures, or straight over about 78 patches of terrain lying on each
  other, took more work, or more stored map records, than one action may use, and a way with a leg
  under half a foot could not be paid for. The player read "This action's
  availability could not be determined"; the Game Master was told to report a defect.
- Test: `a_creature_crosses_the_worst_crowd_on_open_ground`, `a_route_with_a_very_short_leg_is_walked_and_paid_for`
  and `the_player_walks_round_a_crowd_or_is_told_it_is_too_far` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

The rules price each leg of a way once, and look only at the creatures a leg comes near. A short leg
costs its own length, like any other. Terrain that overlaps is added up once along a leg, not looked up
again for each piece of it. A found way brings work and records of its own for its legs and the terrain
on the map, up to a ceiling (`RouteAllowance` in `crates/sylvia-engine/src/expr/eval.rs`), and a straight
way is one with a single leg; every other action keeps the limits it had. A search for a way that runs out is tried once more with fewer corners, and a place the
creatures alone shut in is known at once (`thorough` in `docs/reference/content-formats.md`). A move
that is still too much is refused with "There is no way there that Sylvia can work out. Choose a nearer
place.", and the turn goes on; the same words answer where there is no way at all. The player's map
and the move itself refuse the same ones: pricing a way may take a quarter of that ceiling, and
what is priced within that can be walked with the rest. One whose way round is only longer than the movement
left says "Not enough movement: the way round the creatures in between is longer than the movement left."
