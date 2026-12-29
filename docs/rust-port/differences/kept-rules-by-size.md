# Sylvia lets go of the rules no campaign has used lately

- Part: Rulesets, packages and other content
- Why: Sylvia's memory grew with every version of a ruleset whose campaigns were opened, about 300 MB each
  for SRD Lite, and the tools made from the rules were kept until Sylvia was closed (#1815).
- Test: `crates/sylvia-app/tests/kept_rules.rs`
  (`rules_are_let_go_past_the_budget_and_no_pass_reads_them_in_circles`)

The rules kept ready in memory have at most 64 MiB of source text together and are of at most 16 versions, the
newest always among them; a version's tools go with its rules. A campaign whose rules were let go reads them
again when it is next played, with the same answers.
