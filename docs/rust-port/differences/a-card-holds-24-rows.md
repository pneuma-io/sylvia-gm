# A result card holds 24 summary rows

- Part: Rulesets, packages and other content
- Why: an attack's card had reached the limit of 16, so a rule that adds a fact to it, such as the weapon being
  improvised, had no row left.
- Test: `a_card_holds_24_summary_rows_and_one_more_is_refused_by_its_count` in
  `crates/sylvia-app/tests/direct_projection_runs.rs`.

A Ruleset's result card may have 24 summary rows, where 0.4.1 allowed 16. The `result_card` definition holds the
number, and both the check of a Ruleset and the card shown in play read it there. A Ruleset with a longer card is
refused with the tool's name, how many rows the card has and how many it may have.
