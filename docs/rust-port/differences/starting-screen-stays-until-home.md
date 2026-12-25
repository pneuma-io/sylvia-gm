# The starting screen stays until Home is ready

- Part: Playing
- Why: on start the window showed an empty play page, "No campaign open. Open Home to select or create a
  campaign.", while the saved campaigns were still being read. A player who had just closed a long campaign
  read that it was gone.
- Test: "while a saved campaign loads, the page never says there is none" in
  `tests/frontend_start.browser.cjs`, at desktop and phone width.

The starting screen, with Sylvia reading beside the little map, now stays until Home shows with the
campaigns on it. If part of the start fails, the player still gets Home, which reads the list again;
before, the empty play page stayed.
