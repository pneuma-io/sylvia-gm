# A campaign with a ruleset keeps a character's imported picture

- Part: Settings and providers
- Why: the campaign found the picture through the Character File in the library, so it showed initials
  once that file was deleted.
- Test: `a_campaign_with_a_ruleset_keeps_its_picture_whatever_leaves_the_library`.

A new campaign records the picture's id with each Character File in its party (`portraits::record_pictures`,
the key `picture`), as a No Ruleset campaign already holds its characters whole. The file with the picture
stays until the last campaign that shows it is purged. A character without an imported picture gets no such
key. A campaign started before this still looks in the library.
