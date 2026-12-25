# An update that waits for an answer says where to give it

- Part: Playing
- Why: "Resolve the pending rules decision before updating." didn't say what was waiting or where, for example when a level-up still needed the player's answer in the story.
- Test: `srd_lite_scenarios` `a_level_up_waiting_for_its_answer_holds_the_update_until_it_is_given`

It says "A choice is still waiting for your answer in the story. Answer it, then update." The advice to use Stop Session, which a waiting choice also refuses, is left out until the choice is answered.
