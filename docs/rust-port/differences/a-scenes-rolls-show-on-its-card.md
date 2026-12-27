# A scene's rolls show on its card

- Part: Playing
- Why: a one-line card about the scene, such as "Combat ended", left out the dice of what happened with it.
- Test: "an inline card about no one is a band across Story; about a creature, one line" in
  `tests/frontend_result_card_layouts.test.cjs`.

Rolls sent with such a card are listed under it, in words and with their dice, as on the other cards. A card without
rolls looks as it did.
