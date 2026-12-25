# A target that goes down is no longer aimed at

- Part: Playing
- Why: the map kept the chosen target until it left the map, and a dead creature stays on it. A later attack went to
  the dead creature with Queue lit, and was refused only when it ran: "The target must be alive."
- Test: `tests/frontend_map_lost_target.browser.cjs`, and the played fights in `tests/lab_play.cjs`.

A creature that goes down, or leaves the map, stops being the target. Beside Queue the map then says, for example,
"Guard is down. Choose a target on the map." A creature the player picks while it is already down stays
picked for that action and that turn only, for the actions that are for the dead. Clicking a body's square to walk
there no longer aims at it.
