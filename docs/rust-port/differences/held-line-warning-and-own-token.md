# A character can keep a line with a button, a control can say what to read first, and a spell can be aimed at yourself

- Part: Rulesets, packages and other content
- Why: a panel couldn't say that something of a character's is still going, or offer to end it; nothing
  warned the player that an action would end it; and a click on your own token always meant "act with
  this character", so casting on yourself took about six clicks.
- Test: `frontend_held_lines.browser.cjs` (its last test for #1537), `a_status_control_gives_its_line_and_its_question`,
  `a_caution_is_read_after_the_queued_steps_and_refuses_nothing`,
  `a_status_that_cant_be_worked_out_is_found`, `a_caution_that_cant_be_shown_is_found` and
  `a_spell_may_say_it_can_be_cast_on_its_caster`.

A control can declare `status`, a tool can declare `player_notes.cautions`, and a castable spell
can declare `targeting.self`. The owner works the words out for each character
(`authority/options.rs`), and the page draws them without knowing what they are about. A Ruleset that
declares none of them shows what it showed before. See "A line a character keeps, and what to read
first" in `docs/reference/content-formats.md`.

On the map, a readied spell that may be cast on its caster has a "Cast on yourself" button beside "Select a
target", as well as the click on the character's own token. When the Ruleset marks
its spells this way and the readied one isn't marked, a click there keeps the target already chosen and says "This
can't target your own character. Choose another target." With rules that mark none (SRD Lite before its next
version, a campaign still on it, or any other Ruleset that doesn't), the map has no such button; the click aims the
spell at the character and the rules answer, with the cast or with their own refusal.
Once a cast is queued or done its target is let go, and a spell readied after an attack doesn't take the
attack's target over; before, the old target stayed chosen with Queue lit (#1537).

Once one spell is marked, the ruleset check reports every spell that takes one target and isn't, marked yes or no
(`cast_self_mark_missing`). Builder's draft check lists the same under `warnings` and still accepts the draft; a
draft without any gets the reply it always got. The Builder's skill says so in one sentence (162 bytes).

`player_notes` stands beside `player_controls`, not in it, because 0.4.2 takes a tool with a control key it doesn't
know off the panels. A campaign on a Builder's ruleset made here still has its buttons there, without the warning.
