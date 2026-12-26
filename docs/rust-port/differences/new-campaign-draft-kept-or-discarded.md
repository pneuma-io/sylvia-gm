# New Campaign's draft can be kept or discarded

- Part: Playing
- Why: **Cancel** went Home and kept the unfinished campaign without saying so, and nothing there threw it away.
- Test: "Keep for later brings back what was typed and not saved", "Keep for later keeps every step's choices",
  "what was kept of a draft goes when the draft is deleted for good", "the party step says what is still missing,
  and the draft can be kept or discarded" and "a character made in Builder from the party step comes back" in
  `tests/frontend_new_campaign.browser.cjs`.

**Cancel** is now two buttons. **Keep for later** goes Home and leaves the draft there, with what the player had
typed or chosen on any step since the last Continue: opened again, the form has it, still to be saved. Leaving the
form for another screen keeps it too. Changed answers to an adventure's own questions are the exception when the
player also chose another adventure without Continue: they aren't kept, and the new adventure asks its own. What
is kept goes when the campaign begins or is deleted for good; a draft in the archive or in Trash keeps it. If it
can't be kept, the page stays open and says so. **Discard draft** archives it, so Home's Archived list can still
bring it back; if that fails, the player stays where they are and is told that the draft is still saved and what
to do next. Discard draft shows only for a draft: once Ready to Begin has made the campaign, a start that failed
leaves Keep for later, and while Builder makes a campaign from one prompt its own buttons stand in place of both.
