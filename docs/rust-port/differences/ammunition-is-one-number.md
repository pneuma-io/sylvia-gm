# Ammunition is one number

- Part: Playing
- Why: A crossbow bought in play with its bolts was refused every time: "This ranged weapon requires one
  available piece of its declared ammunition." Arrows bought or sold didn't change the shots left, the pack's
  arrow count never went down, and a spare of the sword in hand couldn't be sold.
- Test: `a_crossbow_bought_with_its_bolts_shoots`, `a_pack_whose_bolts_nobody_counted_shoots_too`,
  `the_last_arrow_shot_leaves_the_pack`, `an_older_packs_arrow_count_becomes_the_shots_left`,
  `arrows_bought_before_the_update_are_shot`, `a_trade_keeps_the_arrows_bought_before_the_update`,
  `arrows_lost_before_the_update_come_back_once`,
  `an_older_pack_that_runs_dry_stays_dry`,
  `a_fight_starts_with_the_packs_arrows_counted`, `arrows_bought_and_sold_change_the_shots_left`,
  `darts_bought_in_play_are_thrown` and
  `a_spare_of_the_sword_in_hand_is_sold` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

What the pack counts is what the weapon can shoot. Buying ammunition adds shots, selling it takes them away,
and each shot takes one from the pack. The last one leaves the pack.

A saved character keeps the shots they had left, and the ammunition they bought before the update, which only
the pack counted. The older rules wrote down the shots taken since the last time spent ammunition was picked up,
so the pack less those shots is what the character has.

**You may find a few arrows more than you had.** If you shot some before the update and picked only part of them
up again, the pack still says how many there were at first. Nothing wrote down the ones you lost, so you get them
back, once.

A character who had run out before the update while the pack still listed some has the number the pack says, once:
nothing in the save says whether those arrows were shot or bought.

A character who sold every arrow before the update but could still shoot sees those arrows in the pack again: where
the two numbers disagreed, you keep what you could already do.

The pack's count is put right when a fight starts, or at the next shot or trade. A ready-made character who can
shoot arrows the pack never listed finds them there then. Two such characters exist (#1551).
Up to twenty arrows that one of them bought before the update can still be lost, because the pack never listed the
first twenty.
