# Options a level chose under 0.4.2 are saved where the rules read them

- Part: Playing
- Why: 0.4.2 kept a level's Metamagic, Fighting Style, Eldritch Invocations and the like only in the words of the
  level's record. The rules now read them from the character's own list, `class_options`.
- Test: `metamagic_chosen_in_042_is_saved_by_the_update` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

The update to the new rules writes the list once for the player's characters and their companions, from what each
level's record says. No card asks for those choices again. An option named by its id in the record is read as well as
one named in words. A character whose levels chose none, and one that already has the list, stays as it is.
