# A panel can say what a character's features do and what its bonuses are

- Part: Rulesets, packages and other content
- Why: a panel could show only the ids saved in a character's record, so the Character panel had
  no skill bonus and never said what a feature does.
- Test: `a_panel_shows_each_characters_lines_worked_out` and
  `a_line_that_can_never_be_worked_out_is_found`.

A panel's data can declare `character_lines`: groups of rows, each with a name, a number, a line on
what it does and whether it stands out, as expressions over the character and the Ruleset's
definitions. The owner works them out for each character the panel shows
(`authority/character_lines.rs`), and what can't be worked out is left out. A Ruleset without the
field shows what it showed before. See "What a panel says about each character" in
`docs/reference/content-formats.md`.
