# A function that comes to nothing gives nothing

- Part: Rulesets, packages and other content
- Why: `if(notes == '', null, notes)` with empty notes stored its own text, so a player could read the formula.
- Test: `expression_failure` `a_function_that_comes_to_nothing_gives_nothing_in_both_modes`

A value written as a function call, such as `if(…)`, is now empty when the function's answer is empty. It used
to be the expression's own text. Text that isn't an expression is still kept as it is.
