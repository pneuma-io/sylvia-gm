# A level can be sent when a choice has nothing left to choose

- Part: Playing
- Why: a choice whose whole list the character already has showed "0 of 1" and kept the level-up card's button off, with nothing to pick and no reason given.
- Test: `srd_lite_scenarios` `a_level_with_nothing_left_to_choose_applies`

A Barbarian with all six skills of the class reaches level 3, where Primal Knowledge adds one more.
The card now says there's nothing left on that list, and the level goes ahead. A refusal to the Game
Master doesn't ask for it either. It works the same for any ruleset that declares its level-ups.
