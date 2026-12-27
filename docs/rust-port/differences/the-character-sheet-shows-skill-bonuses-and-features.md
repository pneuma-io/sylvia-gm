# The Character panel shows each skill's bonus and what each feature does

- Part: Playing
- Why: a player couldn't see the bonus a skill check rolls with, or that the character has a
  Fighting Style or a Weapon Mastery, or what either does.
- Test: "the sheet shows the lines the Ruleset gives: a bonus beside each skill, and what each
  feature does", "a character the Ruleset gives no lines keeps the sheet it had" and "a character's
  lines are text, never markup" in `tests/frontend_character_sheet.test.cjs`.

The panel lists every skill with its bonus and marks the ones the character is trained in. Above
them it names each Fighting Style and each weapon the character has mastered, with one line on what
it does. The Ruleset gives the lines (`character_lines`) and the page works out no number, so a
character of a Ruleset that gives none has the sheet 0.4.2 showed.
