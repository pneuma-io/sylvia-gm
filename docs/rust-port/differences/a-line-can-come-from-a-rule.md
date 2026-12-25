# A panel's line about a character can come from a rule

- Part: Rulesets, packages and other content
- Why: how many free castings a feature has left depends on the level in the class that grants it and on
  what is used up, which an expression can't look up, so no panel could show them (#1427).
- Test: `a_panel_shows_each_characters_lines_worked_out` and
  `a_line_that_can_never_be_worked_out_is_found`.

A group in `character_lines` can name a rule of the runtime in `from`. The owner runs it for each
character on a copy of the campaign and takes the rows it leaves. A group with an expression works as
before. See "What a panel says about each character" in `docs/reference/content-formats.md`.
