# New Campaign warns of a missing character only when this campaign saved one

- Part: Playing
- Why: picking a Campaign Plan could say "A saved Player Character or companion is unavailable" before any
  character was chosen. The form kept the last campaign's Plan and party, and it took a Plan's own fixed
  Player Character for a choice the player had saved.
- Test: "picking a Plan never warns about a character nobody saved, in a first and a second campaign" in
  `tests/frontend_new_campaign.browser.cjs`.

A new campaign now opens with no Plan and no party chosen. The warning, with Reselect party, still comes when
the party this campaign saved isn't in the Plan chosen since, or its content has changed.
