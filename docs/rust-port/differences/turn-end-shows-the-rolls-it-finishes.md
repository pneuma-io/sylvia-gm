# Ending a turn shows the card of each roll it finishes

- Part: Playing
- Why: an attack or spell still open when the turn ended was rolled and counted, and the story showed no
  card for it.
- Test: the browser session `srd-lite-turn-end-cards`, and `frontend_result_card_layouts` `a turn end
  shows the card of each roll it finished, in the order they happened`

When a turn or a fight ends with something still open, the rules finish it first, and finish what the end
itself opened. Each of those now shows its card in the story, in the order they happened, around the card
of the turn's end where it has one. It is the same for a player's character, a companion and a creature,
for any Ruleset, and when the campaign is opened again. The cards were already saved, so a story from
before shows them too.

Such a card has no buttons.
