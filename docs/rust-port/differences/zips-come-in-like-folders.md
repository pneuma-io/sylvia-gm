# Bring in characters, personas and lorebooks from a ZIP

- Part: Playing
- Why: Marinara Engine exports several items at once as a ZIP, and Sylvia asked the player to unpack
  it first.
- Test: `sylvia-app/tests/import_review.rs`: a ZIP of everything, SillyTavern's own folder in a ZIP,
  ZIPs that lie, are locked or damaged, and ones that expand hugely.

"Bring your world into Sylvia" takes ZIP files, chosen by themselves or found in a folder, and lists
what is inside with everything else. Nothing is unpacked onto the disk by its path.
