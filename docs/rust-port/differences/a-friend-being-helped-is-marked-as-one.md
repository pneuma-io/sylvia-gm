# A friend chosen for a help isn't marked like the target of an attack

- Part: Playing
- Why: Healing Word on a companion put the red ring and the red broken line of an attack on them, while the map's
  key says red is "Hostile", and the ring stayed after the spell was cast (#1559).
- Test: `frontend_held_lines.browser.cjs` (its last test), `a_control_says_which_picks_help_its_target` and
  `a_help_that_cant_be_worked_out_is_found`.

A tool can declare `player_notes.helps`. The owner works it out for each spell or value the player can pick
(`authority/options.rs`), and the map marks the chosen creature by it: a double ring with a plus and a dotted line
in the party's colour, "Chosen to help" in place of "Target", the same words when the creature is read aloud, and
an entry in the map's key. With such an action readied, a click on a companion the player controls too aims it at
them; before, it made them the one who acts, and the help had no target. The mark goes when the action is queued or done. A Ruleset that declares nothing shows
what it showed before. See "A line a character keeps, and what to read first" in
`docs/reference/content-formats.md`.
