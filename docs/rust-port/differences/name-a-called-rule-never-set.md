# A called rule may leave a name its caller asks for unset

- Part: Rulesets, packages and other content
- Why: the whole action was refused with the engine's own words when only one name had no value.
- Test: `a_name_handed_back_but_never_set_is_empty_and_recorded` in `crates/sylvia-engine/tests/expression_failure.rs`.

When a rule asks the rule it calls for a name (`export_context`), and that rule went a way that never set
it, the name is empty and the action goes on. The private record names both rules, a Ruleset test that
meets it fails, and an action that declares `failed_values: refuse` is refused once something reads the
name. The Ruleset check still warns about a name that nothing in the called rule ever sets.
