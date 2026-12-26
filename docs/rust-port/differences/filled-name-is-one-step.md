# A ruleset can ask for a filled-in name to stay whole

- Part: Rulesets, packages and other content
- Why: a name with a full stop in it, such as "St. Elm's candle", was divided at the full stop, so a
  count written under it was saved where nothing reads it.
- Test: `only_a_package_that_asks_keeps_a_filled_in_value_whole` in
  `crates/sylvia-app/tests/filled_names.rs`.

A rule writes a field at a path, and a `{name}` in the path is filled in: `actor_state.pack.{item}`.
The names are filled in first, and the path is divided at its full stops afterwards.

A package can now have `whole_filled_names.v1` in its manifest's `compatibility.requires`. Its paths are
divided as the rule wrote them, and each value filled in is part of one step, whatever is in it. This
holds for `set`, `increment`, `decrement` and `set_participant`. The formula `actor_state.pack[item]`
always read the name whole, so such a rule reads back what it wrote.

In such a package a value can't hold a whole path, such as `{place}` with `actor_state.hp`. When a field
begins with one, the action is refused, and the refusal names the rule, the field and the value: a value
is one name, so the steps belong in the rule. A value with full stops further along the path is one name
there, and is not refused.

A ruleset made in Sylvia from a ruleset source has no way yet to ask for this, and reads its paths as
before.

Every other package reads its paths as before, because a player's own ruleset may keep a path in a value:
`actor_state.{track}` with `resources.mana` still writes inside `resources`.

One thing changes for every package. An entity's id may hold full stops, and a path that starts with such
an id now reaches that entity. Before, the write went nowhere or to the wrong place.

The package's choice is read by `filled_names_of` in `crates/sylvia-app/src/package_mechanic.rs`. The
paths are divided by `field_steps`, and `refuse_a_filled_path` refuses, in
`crates/sylvia-engine/src/exec/effects.rs`.
