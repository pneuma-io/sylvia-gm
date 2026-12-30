# A queued row is checked behind the rows before it

- Part: Playing
- Why: each row's warning came from the game as it was, so "Use this set" behind "Equip" said that a weapon had
  to be prepared first, though Execute ran both. A player who believed it took the step out again.
- Test: `player_options` `a_queued_row_is_checked_behind_the_rows_before_it`

A row now says what its button would say behind the same rows, and only that: it is worked out on the same copy of
what the player knows, where the rows before it have run. Taking a row out or moving one asks again for every row.
The code is `check_behind` in `crates/sylvia-app/src/authority/direct_actions.rs`.
