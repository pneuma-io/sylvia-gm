# Execute runs a queue the campaign changed under

- Part: Playing
- Why: a message to the Game Master between queueing an action and Execute made Execute refuse it: "Campaign changed
  outside this sequence. The queued actions were not run." Nothing in the rules was against the action, for Review
  remaining actions and a second Execute ran it.
- Test: `frontend_queue_refusals` `an action queued before a message to the Game Master still runs when Execute is
  pressed`, and three in `frontend_default_queue`

When nothing in the queue has run yet, Execute reads its actions again against the campaign as it is now and runs
them. An action the rules refuse leaves the queue with its reason, as before. If the actions can't be read again, they
are set aside with one sentence. An action whose preview shows something else than before waits for a second press. A
queue that stopped after some of its actions ran still asks for Review remaining actions, in the words "The campaign
changed after you queued this." The code is `carryOnQueuedActions` in `src-tauri/frontend/action-queue.js`.
