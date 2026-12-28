# A level adds the Hit Points a feature or trait gives

- Part: Playing
- Why: a level worked out from the player's choices left these Hit Points out, so a Sorcerer with Draconic Sorcery and
  every Dwarf had too few.
- Test: `a_ready_made_character_has_the_printed_hit_points_at_every_level_to_5` in
  `crates/sylvia-app/tests/character_building_vectors.rs`.

Draconic Resilience gives 3 more maximum Hit Points with the subclass and 1 more at each Sorcerer level after it.
Dwarven Toughness gives 1 more at every level, in any class. SRD Lite adds both itself, whether the player takes the
level on the card, the Game Master proposes it, or a companion takes it. The card says so before the level is taken:
"4 + Con 1 + Draconic Resilience 1".

A Ruleset lists such features in `definitions.srd_hit_point_features`.
