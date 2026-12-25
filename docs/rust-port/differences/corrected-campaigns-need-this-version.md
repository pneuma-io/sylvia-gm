# After an update corrects a character, Sylvia 0.4.2 can't open the saved campaigns

- Part: Rulesets, packages and other content
- Why: 0.4.2 doesn't know what a correction is, and would call the saved campaigns damaged.
- Test: `a_corrected_campaign_plays_on_and_updates_again` in `crates/sylvia-app/tests/character_corrections.rs`.

The first update that corrects a character marks the saved data as made by a newer version. Sylvia 0.4.2 and
earlier then say so and open none of that player's campaigns. Saved data without a corrected character still
opens in 0.4.2. An exported campaign says the same only if that campaign was corrected.
