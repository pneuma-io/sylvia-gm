# An action its rules mark happens as it is pressed

- Part: The queue of actions
- Why: outside a fight, changing weapons waited for the Game Master's reply though it needs none.
- Test: `an_action_at_once`; `frontend_default_queue` "a marked action on its own runs as it is pressed, asks nobody for a story and leaves the queue empty", "an action marked false, or not marked, waits in the queue as before", "a marked action waits behind one already queued, and Execute runs both with one story", "when the owner finds that a marked action no longer runs at once, it stays queued"

A Ruleset can mark an action `runs_at_once` with a condition. While it holds and nothing else is queued, a press
does the action: its result card is in the Story at once, the queue stays empty, and no Game Master reply is
asked for. The next request to the Game Master says what happened. An action without the mark is queued as
before.
