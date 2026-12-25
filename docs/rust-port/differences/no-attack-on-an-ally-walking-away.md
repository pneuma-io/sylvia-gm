# Walking away from an ally doesn't offer them an attack

- Part: Rulesets, packages and other content
- Why: an ally who had recorded how they feel about somebody else was treated as hostile to you too.
- Test: `walking_away_from_an_ally_draws_no_attack` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

The movement rule asked whether each creature you leave is hostile to you. When that creature had
recorded an attitude to someone, but none to you, the question had no answer and its text was read as
"yes": your move stopped beside your ally, who was offered an Opportunity Attack on you. Now only a
creature that is hostile to you, or is fighting you and not friendly to you, is offered one.
