# A rule can go through an object whose names it doesn't know

- Part: Rulesets, packages and other content
- Why: `for_each` walks a list, and nothing gave a rule an object's field names, so a rule could only reach the names it already listed.
- Test: `an_objects_field_names_are_listed`, `a_rule_goes_through_an_objects_fields`

`keys(object)` gives an object's field names as a list, in alphabetical order. Null gives an empty list. The
message that lists the available functions names it too. A ruleset that doesn't use it is unchanged.
