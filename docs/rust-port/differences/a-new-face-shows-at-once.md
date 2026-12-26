# Somebody met during play has their picture beside their words at once

- Part: Playing
- Why: the page read who has a portrait only when the campaign was opened or the panels' cast changed. Somebody
  the Game Master brought in during play is in no panel, so their words stood without a picture until the
  campaign was opened again.
- Test: `tests/frontend_portraits.browser.cjs` (`somebody met during play has their portrait beside their first
  words, with one more question to the owner`)

A speech box that names somebody without a picture asks the owner once more. Somebody who has none is asked
about once while their words are on the page. A speaker the player can't name yet is never asked about.
