# You can put a campaign down with a question open

- Part: Playing
- Why: while the rules were waiting for your answer ("Choice required"), Stop Session, Rename, Archive,
  Trash, Restore and permanent deletion were all refused, and the page said only "rejected".
- Test: `a_question_waits_for_the_player_who_stops_the_session`,
  `a_question_waits_when_the_reply_beside_it_is_stopped`,
  `a_question_outlives_a_rename_the_archive_and_the_trash`, `a_campaign_with_a_question_open_is_deleted_for_good`
  and `a_rules_update_waits_for_the_open_question` in `crates/sylvia-owner/tests/question_set_aside.rs`;
  `a roll the player has seen stands: the card asks for an answer, until the rules refuse one` and
  `a question waits while its session is stopped` in `tests/frontend_mechanics_choices.test.cjs`;
  `a stopped campaign with a question open is archived` in `tests/frontend_saved_sessions.test.cjs`; and
  `tests/open_question.cjs` in the real app.

Stop Session now stops the session and keeps the question. While the session is stopped the question
stays on the page with its buttons held, and says to press Resume Session. After that you answer it or
set it aside as before, also when you closed Sylvia in between.

A campaign with a question open can also be renamed, archived, moved to Trash, restored or deleted for
good. Restoring it brings the question back as it was. Updating its rules or adding another adventure
still waits for the question, and says "Answer or set aside the open question first." When the dice are
already rolled, its card offers no "Set aside", and the sentence is "Answer the open question first."
After the rules have refused an answer the card offers "Set aside" again, and the sentence with it.

A campaign in which you had answered such a question could not be deleted for good either: the deletion
was undone each time and the campaign stayed in Trash. It is deleted now.

When one of these fails, the page now gives the reason instead of "rejected".
