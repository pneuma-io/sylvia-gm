# A newer button can take an older one's place, and a list can say what belongs in it

- Part: Rulesets, packages and other content
- Why: a released button has to stay as it is for saved campaigns, so a better one beside it gave the
  player two buttons for one thing.
- Test: `rules_update` `a_shipped_campaign_takes_a_newer_control_beside_the_one_it_replaces`, and
  `player_options` `a_saved_campaign_takes_an_update_whose_newer_control_stands_in`,
  `a_newer_control_takes_the_older_ones_place_while_its_tool_is_on_offer`,
  `a_newer_control_alone_is_listed_like_any_other` and `a_choice_lists_only_the_values_that_belong`

A Ruleset author names the older control with `replaces`. The player is shown one of the two: the
newer one when the character has it and its action is on offer, and otherwise the older one. A step
already queued from the older one still runs. A saved campaign takes such an update. As before, it
can't take one that changes or drops the older control.

A list the player picks from can also say which values belong in it with `where`, so a list of
carried armor holds only armor.

The Builder's instructions and its format definitions describe both words, so the Builder can write them
in a Ruleset it makes or revises.
