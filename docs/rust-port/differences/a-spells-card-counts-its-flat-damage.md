# A spell's card counts the damage added to its dice

- Part: SRD Lite
- Why: Magic Missile's card showed its dice alone as the damage rolled, 5, beside the damage dealt, 7. Neither was
  the 8 that three darts did, and nothing said that the target had only 7 Hit Points left (#1719).
- Test: `magic_missiles_card_adds_up`, `finger_of_deaths_card_counts_its_flat_damage` and
  `darts_rays_and_beams_are_shared_when_the_player_asks` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

The card shows the dice, what the darts add to them, and the total: 5 + 3 = 8. The details say the same. When the
target had fewer Hit Points than that, its row says so: "Automatic hit; damage 7; there were no more Hit Points to
take". A dart of a shared Magic Missile says it on its own row.

Finger of Death's 30 is counted on its card the same way. What the spells do is unchanged.
