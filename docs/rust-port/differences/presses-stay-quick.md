# A press late in a long fight takes no longer than one early in it

- Part: Playing
- Why: every press read the whole campaign's history and every saved message several times, so each
  one took longer than the last.
- Test: `a_press_reads_no_more_late_in_a_fight_than_early` and
  `a_new_queue_is_not_looked_for_in_every_saved_message` in `crates/sylvia-app/tests/press_reads.rs`.

Queuing a press, running it and reading the queue now read the campaign as it stands
(`campaign_now`), the one action or panel they need, and a queue by its message id. What a press does,
saves and shows is unchanged.

The tests count SQLite's own steps (`read-meter`, a feature only test builds enable), so a search
through the history that returns one row fails them too. The one thing that still grows is the look
through the campaign's turns for the open one: one short row a turn.
