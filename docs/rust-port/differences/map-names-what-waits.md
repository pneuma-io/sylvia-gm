# The line under the map names the step that waits in the queue

- Part: Playing
- Why: a step queued from Inventory or a tile left an older press there, such as "Queued End turn"
  (#1381).
- Test: `the map names the step that waits, never the last turn's final press` and `a press in
  another panel is named there and on the map, in its own words`
  (`tests/frontend_compact_queue.test.cjs`).

The line comes from the queue itself. The words of the player's press are used only while the step
that press added is still waiting; otherwise the map names the last step that waits. The map shows
the line whichever panel queued the step.
