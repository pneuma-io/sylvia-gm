# A Game Master's reply no longer loads the campaign's whole history for each of its steps

- Part: Playing
- Why: before its first request, a reply loaded the whole history up to fourteen times after a press
  and up to six after a message, and again for each Campaign File save and as it ended, so the wait
  grew all through a campaign.
- Test: `a_reply_never_loads_the_whole_history_and_loads_its_chat_once` in `crates/sylvia-owner/tests/reply_reads.rs`, and
  `targeted_campaign_reads_match_the_whole_campaign` in
  `crates/sylvia-app/tests/targeted_session_reads.rs`.

Each step now asks for the part it uses (`sylvia_store`'s `history_reads`): the words the player was
shown, one attempt's events, some actions' records or events, or the committed actions' ids. Each part
is read when its step runs, so a step still sees what an earlier one saved. What a reply is sent, does,
saves and shows is unchanged but for the last point below.

The page's own reads of the whole story, and of what an unfinished reply saved, still load it.

One result differs: an old message that can no longer be read used to refuse every Campaign File save.
A save no longer reads it, so it goes through. Test:
`a_damaged_old_message_does_not_stop_a_campaign_file_save` in `crates/sylvia-app/tests/campaign_file.rs`.
