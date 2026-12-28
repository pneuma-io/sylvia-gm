# A Druid takes a Beast's form

- Part: Playing
- Why: Wild Shape was a count on the character sheet, and no rule let a player use it.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (the `wild_shape` plays of `plays/druid.json` and
  `plays/beside_the_book.json`), and `a_druid_learns_their_forms_and_gains_levels_as_a_wolf`
  (`sylvia-owner/tests/srd_lite_scenarios.rs`).

A Druid of level 2 or higher picks one of the forms on their sheet and becomes that Beast, for half their
Druid level in hours. They have the Beast's Armor Class, Speed, senses and physical scores, keep their own
Hit Points, mind, languages, feats and class features, and use the better of the two for each saving
throw and skill. How far they jump goes by the Beast's Strength. They gain Temporary Hit Points equal to their Druid level.

On the map "Attack in this form" has the Beast's own attacks, with everything its stat block adds. An
Opportunity Attack is made with them too. Weapons and spells are off and say why. A spell the Druid
already concentrates on goes on.

A Beast larger than the Druid takes its room on the map. If it doesn't fit where they stand, they are moved
to the nearest spot where it does, no farther than the Beast's own half width, and the card says how far.
Without such a spot the change is refused and nothing is spent. The same goes for changing back.

The form ends when its time runs out, when the Druid leaves it with a Bonus Action, is Incapacitated or
dies. Their gear merges into the form; letting it fall or wearing it can't be chosen yet.

A Druid who hasn't chosen their forms sees the button off, with "Choose your Wild Shape forms first."; a press
opens the card. For that, a feature's `needs` takes `opens: between_levels`, as a tool's `pre_conditions` do.

The card of Druid level 2 no longer names Wild Companion, which no rule carries out.
