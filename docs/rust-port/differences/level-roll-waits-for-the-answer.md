# Hit Points at a level are rolled once the player takes the level

- Part: Rulesets, packages and other content
- Why: the question before a level showed the Hit Points already rolled. "Keep current level" threw the roll away and asking again rolled again, so a player could repeat it until the roll was high.
- Test: `srd_lite_scenarios` `a_declined_level_gives_no_second_hit_point_roll`

The question now says "1d8 + 1 HP, rolled when you apply it". The die is rolled when the player
chooses "Apply level-up", and the result shows it as before. Fixed Hit Points read as they did.
