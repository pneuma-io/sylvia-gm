# The panels call a spell, a condition or a resource what the ruleset calls it

- Part: Rulesets, packages and other content
- Why: the page made a name out of the id, so Hunter's Mark read "Hunters Mark" and no apostrophe, small
  word or bracket could be right (#1426).
- Test: `frontend_names.browser.cjs`, `a_panel_holds_the_names_the_rules_give`,
  `every_id_a_panel_can_show_without_a_name_is_found_where_it_is_listed`,
  `a_declaration_that_gives_no_names_is_found` and
  `a_shipped_character_shows_no_id_without_a_name`.

A panel's data can declare `names` by kind, mostly as the path of a table the rules already read. The
owner puts the names in (`authority/panel_names.rs`), and every panel, the action queue and the
start screen use them. A ruleset that declares none shows what it showed before. See "What a panel
calls the ruleset's things" in `docs/reference/content-formats.md`.
