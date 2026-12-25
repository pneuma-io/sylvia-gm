# New Campaign calls a character's gear by its proper name

- Part: Playing
- Why: the preview of a ready-made character showed the rules' own ids with the underscores taken
  out, and put a number after an id instead of a count before a name.
- Test: `a_ruleset_row_names_what_the_starters_carry` and
  `tests/frontend_starter_characters.browser.cjs`.

A ruleset gives its items names, and the pack panel in play shows them. New Campaign has no pack
panel to read, so it tidied the ids. Each Ruleset in the list New Campaign reads now carries
`item_names`, the names that Ruleset declares (`creation_catalog::declared_item_names`), and the
preview writes the pack the way the panel in play does. A Ruleset that names no items has no
`item_names`, and the page tidies the ids as before.
