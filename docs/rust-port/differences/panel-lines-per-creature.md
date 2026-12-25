# A panel can say what is on each creature the player is shown

- Part: Rulesets, packages and other content
- Why: a panel's lines were for characters only, and read a saved number. A creature in a fight had
  none, and a number the rules work out (such as Armor Class with a spell on it) needed a second
  copy of the rule, or was shown wrong.
- Test: `a_panel_shows_lines_for_each_creature_the_player_is_shown`,
  `a_line_that_can_never_be_worked_out_is_found` and
  `a_tool_that_only_reads_is_told_from_one_that_writes_or_rolls`.

A group of `character_lines` may say `for: creatures`, name a procedure of the Ruleset's in
`worked_out_by`, and give a row's time left in `ends`. The procedure runs on one copy of the campaign
as the player knows it, made once for a read of the panels, which refuses every write
(`authority/character_lines.rs`, `PlayerActionChecker::work_out`). A creature the player isn't shown
has no lines. A Ruleset that uses none of the three shows what it showed before. See "What a panel
says about each character" in `docs/reference/content-formats.md`.
