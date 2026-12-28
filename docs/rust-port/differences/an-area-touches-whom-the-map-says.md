# A creature's blast touches whom the map says, and a wall stops it

- Part: Rulesets, packages and other content
- Why: a creature's round blast counted whole squares, so it touched creatures a player's blast of the same size
  wouldn't, and a blast or an emanation went through walls. A push of more than 10 feet was refused, and six
  attacks and saves with one weren't carried out.
- Test: `a_spittle_catches_what_a_round_blast_would`, `a_cloud_stops_at_a_wall`,
  `a_long_push_goes_as_far_as_the_way_is_free` and the bands `the_next_creatures_entries_play_by_the_book_1` to
  `the_strongest_creatures_entries_play_by_the_book_4` in
  `crates/sylvia-owner/tests/srd_lite_scenarios/creature_entries.rs`.

- A sphere touches each creature whose body is within its feet of the point it bursts at. An emanation keeps the
  shared measure between two bodies. Who stands wholly behind something solid isn't touched by either.
- A push goes straight away from the creature, as far as the way is free, up to the feet the book gives.
- Repulsion Breath of the four Bronze Dragons, the Mimic's Bite and the Bites of a Swarm of Venomous Snakes are
  carried out. So are the pushes of Whirlwind and Hammer Throw, what Corrupting Touch does while its curse lasts, and
  Restrained while Whelm or the Tarrasque's Bite holds.
