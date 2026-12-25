# A token on the map shows the side the rules use

- Part: Rulesets, packages and other content
- Why: the page guessed a creature's side from a word on its body and from its kind, and the rules
  worked it out for themselves, so a token could be red while the rules counted the creature as the
  party's friend.
- Test: `a_map_shows_the_sides_the_rules_work_out` and `a_rule_for_a_maps_sides_that_cant_run_is_found`.

A map's source can name the rule that works out the sides (`sides`). The owner runs it on a copy of
the campaign when it reads the panels, and puts `ally`, `hostile` or `neutral` on each creature the map
shows (`authority/map_sides.rs`). A Ruleset without the field shows what it showed before. See "Whose
side a creature on a map is on" in `docs/reference/content-formats.md`.

The Party panel's "Contacts" no longer repeats a creature that the Encounter panel lists. Before, any
enemy whose body on the map said `hostile` was in both.
