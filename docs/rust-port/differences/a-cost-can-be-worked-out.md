# What an action costs can be worked out from what it's asked to do

- Part: Rulesets, packages and other content
- Why: a cost was a fixed number, an input or a measured fact, so an action whose cost depends on how much it changes had to charge the same every time.
- Test: `an_amount_is_worked_out_from_the_inputs`, `a_spends_amount_may_be_worked_out_from_what_a_condition_can_read`

A payment's `amount` may be an expression over the tool's inputs and the Ruleset's definitions, the same
values its `when` reads. The player sees the number it comes to. When it comes to 0 or less, the payment isn't
part of the cost. The ruleset check reports one that doesn't parse or reads anything else.
