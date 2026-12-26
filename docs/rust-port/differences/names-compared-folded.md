# A formula can compare two spellings of a name

- Part: Rulesets, packages and other content
- Why: a rule could compare text only letter by letter, so a ruleset had to list every spelling of a
  name it wanted to know.
- Test: `spellings_that_differ_in_case_and_spaces_fold_to_one_text` in
  `crates/sylvia-engine/tests/expression_eval_vectors.rs`.

`folded(value)` gives a text in lower case, with each run of white space as one space and none at either
end. Nothing else changes: hyphens, full stops, apostrophes, brackets, digits and accents stay. Anything
but text is refused, null too.

`folded` was no function before, so no rule that works today reads differently. The message for a name
that is no function lists `folded` with the others. The Builder's own list of functions doesn't have it
yet.

The code is `folded` in `crates/sylvia-engine/src/expr/collections.rs`.
