# A character can keep a line with a button, a control can say what to read first, and a spell can be aimed at yourself

- Part: Rulesets, packages and other content
- Why: a panel couldn't say that something of a character's is still going, or offer to end it; nothing
  warned the player that an action would end it; and a click on your own token always meant "act with
  this character", so casting on yourself took about six clicks.
- Test: `frontend_held_lines.browser.cjs`, `a_status_control_gives_its_line_and_its_question`,
  `a_caution_is_read_after_the_queued_steps_and_refuses_nothing`,
  `a_status_that_cant_be_worked_out_is_found`, `a_caution_that_cant_be_shown_is_found` and
  `a_spell_may_say_it_can_be_cast_on_its_caster`.

A control can declare `status`, a tool can declare `player_controls.cautions`, and a castable spell
can declare `targeting.self`. The owner works the words out for each character
(`authority/options.rs`), and the page draws them without knowing what they are about. A Ruleset that
declares none of them shows what it showed before. See "A line a character keeps, and what to read
first" in `docs/reference/content-formats.md`.
