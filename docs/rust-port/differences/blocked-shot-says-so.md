# A blocked shot is off, and names what is in the way

- Part: Playing
- Why: an attack on a target wholly behind something on the map could be queued, and was then refused
  without saying what was in the way.
- Test: `srd_lite_controls` `an_attack_button_names_what_blocks_the_way`, and `srd_lite_scenarios`
  `a_blocked_throw_names_what_is_in_the_way`

With an attack and a target chosen, Queue is off and the player reads, for example, "Stranded wagon is in
the way. Move to where you have a clear line to the target." The attack buttons ask the same measure of
the line the attack itself asks.

It names only what the player's map shows. When something the map doesn't show is in the way, nothing is
said before the press, and the attack is refused as before.
