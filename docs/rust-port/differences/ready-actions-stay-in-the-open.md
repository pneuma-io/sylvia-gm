# An action that is ready isn't hidden under "unavailable now"

- Part: Playing
- Why: a panel drawn again while the rules were still being asked folded every action away under "N unavailable
  now", and the ready ones stayed there until something else redrew the panel (#1771).
- Test: "an action goes where its answer puts it, and waits where it was: beside a spell list" and "...: without
  one" in `tests/frontend_ready_in_the_open.browser.cjs`.

In a character's panel and in Inventory, an action whose answer is still to come is off for that moment and
stays where it was: in the open, or under "N unavailable now" if the rules refused it last time. When the
answer arrives, it moves by itself: a refused action goes under "N unavailable now", one that can be used comes into the open.
A fold the player opened stays open. When the rules can't be asked at all, no action moves.

The code is `actionPlacesMarkup` and `placeAnsweredActions` in `src-tauri/frontend/panel-cards.js`.
