# An update that waits for an answer says so

- Part: Playing
- Why: "Resolve the pending rules decision before updating." didn't say what was waiting, for example when a level-up still needed the player's answer in the story.
- Test: `srd_lite_scenarios` `a_level_up_waiting_for_its_answer_holds_the_update_until_it_is_given`

It says "Answer or set aside the open question first.", or "Answer the open question first." when the card offers no "Set aside" (`stop-with-a-question-open.md`). The advice to use Stop Session is left out until the question is gone, because stopping keeps it.
