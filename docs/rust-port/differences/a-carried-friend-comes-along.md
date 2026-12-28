# The friend a Monk takes along with Step of the Wind moves on the map

- Part: Rulesets, packages and other content
- Why: the friend was named on the card, but their figure stayed where it was when the Monk moved.
- Test: `a_friend_carried_past_an_enemy_draws_no_attack` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

From level 10, a Monk who pays a Focus Point for Step of the Wind may take a willing creature within
5 feet along until the turn ends. The friend now moves with every step of the Monk's move. They keep
their side of the Monk. If that place is taken, or a wall is in between, they swing round to the
nearest free place beside the Monk. Nobody gets an Opportunity Attack against them for it, and they are never in the Monk's
way. The move's card says that they come along. If there is no room, they stay behind and the card says
that too.

On the map, "within 5 feet" is measured when the friend is chosen. Before, the number in the call was
believed.
