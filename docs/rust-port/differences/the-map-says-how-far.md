# The Combat map says how far your target is, from the edge of one circle to the edge of the other's

- Part: Playing
- Why: you chose a target and only a refusal told you that it was too far away. The distance to a chosen place was counted from the middle of your figure and in whole feet, which isn't how the rules measure it.
- Test: `frontend_action_sequence_bridge` `the strip says how far the chosen target is, from circle to circle, when the rules give creatures circles`, `a queued spell says how far its place is from the edge of the circle of its caster, a move how far its middle goes`

With a target chosen, the line under the action reads "Target: Grey Wolf, 5.1 ft from Neri", or "beside Neri" when
the circles touch. A spell's place is measured from the edge of the caster's circle, a move from its middle. Distances
and the movement left read to a tenth of a foot; what is left is rounded down.

Only creatures on the player's own map have a number, and only where the rules declare the circles creatures control.
