# An area's card says nothing of a creature the player can't see

- Part: Rulesets, packages and other content
- Why: the card of a spell or breath that fills an area named every creature it caught, with its saving throw and its
  damage, also a hidden one or one the player's map doesn't show.
- Test: `an_area_that_bursts_tells_nothing_of_a_creature_the_player_cannot_see`,
  `an_area_that_starts_at_its_caster_tells_nothing_of_a_creature_the_player_cannot_see`,
  `a_breath_tells_nothing_of_a_creature_the_player_cannot_see`,
  `an_area_that_lasts_tells_nothing_of_a_creature_the_player_cannot_see`,
  `an_areas_card_names_only_the_creature_the_player_sees` and
  `an_areas_card_tells_nothing_of_an_invisible_creature_and_the_gm_is_told` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

An area still does to such a creature all that it did before. The card leaves it out: no row, die, count or total comes
from it. When the area caught nobody else, the card is the same as one that caught nobody. The Game Master is told what
happened to the creature, and to keep it from the player.

Every such card now goes through one rule, `keep_srd_area_rows`, which asks `read_srd_player_sight`, as the cards of
attacks and class features do. A creature the player sees is on the card as before.
