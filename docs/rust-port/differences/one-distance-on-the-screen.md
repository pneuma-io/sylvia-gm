# The Combat map and the queue give one distance to a target, and give it once

- Part: Playing
- Why: the box under the map measured from the middle of one creature to the middle of the other, beside a line
  that measures from circle to circle: "Distance 16.97 ft" over "9.5 ft from Bram Alder". A queued spell gave
  both in one row. After a queued move, the queue still counted from where the character stood before it. The card
  of a move rounded to whole feet what the line gives to a tenth: "Moves 5.4 ft", then "Distance 5 ft".
- Test: `crates/sylvia-app/tests/one_distance_on_the_map.rs`, `frontend_backend_map_preview` `the preview box
  leaves out the distance the line under the action gives, and only that one`, `frontend_action_sequence_bridge` `a
  queued step gives one distance to its target, from where the move queued before it ends`,
  `frontend_result_card_layouts`, and `tests/srd_lite_click_through.cjs`

Where the rules declare the circle each creature controls, the box measures as the rules do: from edge to edge, a
place from the edge of the caster's circle, a move from the character's middle, with a height between them, to a
tenth of a foot. The line under the action says it, so the box leaves it out and keeps what the line to the target
meets. A queued attack or spell reads "Target: Grey Wolf · 2.8 ft away", counted from where the move queued before
it ends.

Feet on a card and a route's length read to a tenth too: "Distance 5.4 ft, Movement spent 5.4 ft". What is left is
rounded down, as it is on the Combat map, so it never reads as more than there is.

With rules that declare no circles, the box and the queue say what they said.
