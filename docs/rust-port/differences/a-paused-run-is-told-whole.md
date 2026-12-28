# A turned creature's run is told whole after a pause

- Part: Rulesets, packages and other content
- Why: when an Opportunity Attack paused a turned creature's run, the card that followed left out the feet from before the pause.
- Test: the play `turn_undead/runs-on-past-a-miss` in `crates/sylvia-owner/tests/srd_lite_features/plays/beside_the_book.json`.

The card counts all the feet the creature covered this turn, however often it was paused.
