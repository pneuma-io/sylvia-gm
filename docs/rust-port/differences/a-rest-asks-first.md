# A rest asks before it runs

- Part: Playing
- Why: Short Rest and Long Rest stand side by side in the Character panel, and one press on either ran at once.
  Hours passed for the whole party, saved, with no way back from a wrong click.
- Test: the three tests about a rest in `tests/frontend_queue_refusals.browser.cjs`, and the played rests in
  `tests/srd_lite_class_actions.cjs`.

A press on either rest now opens a box with Cancel and the rest's own name. Cancel and Escape pass no time and queue
nothing. A rest that already waits in the queue, for example after a restart, asks when Execute is pressed; Cancel
keeps the whole queue as it is.

The page decides by what the ruleset declares: the action needs confirmation, runs at once, and is offered only
outside a fight. End turn runs at once in a fight and stays one press. The box says what the action does in the
ruleset's own words, its player preview's `subtitle`, and "This happens at once for the whole party" where the
ruleset gives none.
