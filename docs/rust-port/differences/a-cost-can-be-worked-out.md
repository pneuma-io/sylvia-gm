# What an action costs can be worked out from what it's asked to do

- Part: Rulesets, packages and other content
- Why: a cost was a fixed number, an input or a measured fact, so an action whose cost depends on how much it changes had to charge the same every time.
- Test: `an_amount_is_worked_out_from_the_inputs`, `a_spends_amount_may_be_worked_out_from_what_a_condition_can_read`, `a_tool_may_name_what_it_works_out`, `a_ruleset_that_works_values_out_says_so`

A payment's `amount` may be an expression over the tool's inputs and the Ruleset's definitions, the same
values its `when` reads. The player sees the number it comes to. When it comes to 0 or less, the payment isn't
part of the cost. The ruleset check reports one that doesn't parse or reads anything else.

A tool may also name values with `works_out`: each is worked out once, before the tool's pre-conditions, and
the pre-conditions, the cost and the effects read it by that name. So a refusal, a price and a result that
depend on the same count can't disagree. A Ruleset that uses either requires `worked_out_values.v1`.
