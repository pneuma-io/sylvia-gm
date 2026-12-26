# A name filled into a field's path is one step, whatever is in it

- Part: Rulesets, packages and other content
- Why: a name with a full stop in it, such as "St. Elm's candle", was divided at the full stop, so a
  count written under it was saved where nothing reads it.
- Test: `a_count_is_set_raised_and_lowered_under_any_name` in `crates/sylvia-engine/tests/filled_names.rs`.

A rule writes a field at a path, and a `{name}` in the path is filled in: `actor_state.pack.{item}`.
The names were filled in first, and the path was divided at its full stops afterwards. The path is now
divided as the rule wrote it, and each value filled in is part of one step. This holds for `set`,
`increment`, `decrement` and `set_participant`. The formula `actor_state.pack[item]` always read the
name whole, so a rule now reads back what it wrote.

An entity's id may hold full stops. A path that starts with such an id now reaches that entity.

Nothing changes for a value without a full stop. In every ruleset that comes with Sylvia, no path needs
a value to hold more than one step, and `every_path_in_the_rules_that_come_with_sylvia_resolves_as_before`
checks their paths.

A player's own ruleset may have kept a whole path in one value, such as `{place}` with `actor_state.hp`.
When a field begins with one, the action is refused, and the refusal names the rule, the field and the
value: a value is one name, so the steps belong in the rule. A value with full stops further along the
path is one name there, and is not refused.

The code is `path_steps_with` in `crates/sylvia-engine/src/exec/template.rs`, and `field_steps` and
`refuse_a_filled_path` in `crates/sylvia-engine/src/exec/effects.rs`.
