# A panel can say what an action, a condition or an item does

- Part: Rulesets, packages and other content
- Why: the panels showed a button, a condition and a carried item by name alone, so a player had
  to know the rules already or ask.
- Test: `a_control_condition_or_item_without_a_text_is_found_where_it_is_declared`.

A panel's data can declare `explanations`: a text in the player's words for each control, condition
and item. The ruleset check reports each control, named item and listed condition without one, and
each text no panel can show. Neither keeps a package from installing, and a Ruleset without the
field shows what it showed before. See "What a control, a condition or an item does" in
`docs/reference/content-formats.md`.
