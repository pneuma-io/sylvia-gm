# After an update changes a character's saved values, Sylvia 0.4.2 can't open the saved campaigns

- Part: Rulesets, packages and other content
- Why: 0.4.2 doesn't know what a correction is, and would call the saved campaigns damaged.
- Test: `a_corrected_campaign_plays_on_and_updates_again` in `crates/sylvia-app/tests/character_corrections.rs`.

The first update that corrects a character, or moves a value the new rules keep elsewhere, marks the saved data as made by a newer version. Sylvia 0.4.2 and
earlier then say so and open none of that player's campaigns. The review of the update says it before the player
accepts: "After this update, your saved campaigns can't be opened in Sylvia 0.4.2." Saved data without such a character still
opens in 0.4.2. An exported campaign says the same only if that campaign's characters were changed.
