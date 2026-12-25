# The distance to a target reads before you queue

- Part: Playing
- Why: with an attack and a target chosen, the map said "Map preview available" and nothing of how far
  away the target was. The app had worked the distance out, but the page turned its card away, because
  the card lacked parts the page asks of every card.
- Test: "the page draws every preview card the app can make" in `tests/frontend_preview_cards.test.cjs`,
  and `tests/frontend_map_distance.browser.cjs` at desktop and phone width.

Under the map the player now reads, for example, "Distance 30 ft" and below it what the line to the
target meets, both without scrolling. A whole distance reads as a whole number, in the queue too ("30 ft",
not "30.0 ft"). The card no longer counts what the line meets, since the page names it. "Map preview
available" is left for a drawing with nothing else to say.

The card is built by `project_result_card`, as a Ruleset's own preview cards are
(`crates/sylvia-app/src/map_segment_preview.rs`). `the_page_test_reads_the_cards_the_app_makes` keeps the
cards the page test reads in step with the ones the app makes.
