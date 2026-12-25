# A grapple ends when the grappler is out of reach or knocked out

- Part: Rulesets, packages and other content
- Why: a creature stayed Grappled however far away the grappler went.
- Test: `a_grapple_ends_when_the_grappler_walks_away` and
  `a_grapple_ends_when_the_grappler_is_knocked_out` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

Only the Escape action ended a grapple made with an Unarmed Strike. Now it also ends, as in SRD
5.2.1, when the two creatures are more than 5 feet apart on the Combat map, whichever of them moved,
and when the grappler is Incapacitated or falls to 0 Hit Points. The card of the move, the shove or
the strike says who is no longer held. A grapple already running when a campaign takes this version
ends as it did before. A grappler who is knocked out by
an Opportunity Attack on the way lets go when that move is over.
