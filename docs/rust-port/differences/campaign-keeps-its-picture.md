# A campaign with a ruleset keeps a character's imported picture

- Part: Playing
- Why: the campaign found the picture through the Character File in the library, so it showed initials
  once that file was deleted.
- Test: `a_campaign_with_a_ruleset_keeps_its_picture_whatever_leaves_the_library`.

A new campaign records the picture's id with each Character File in its party (`portraits::record_pictures`,
the key `picture`), as a No Ruleset campaign already holds its characters whole. The file with the picture
stays until the last campaign that shows it is purged. A character without an imported picture gets no such
key. A campaign started before this still looks in the library. An adventure added to a campaign keeps the
picture, as it is the same campaign.

The Game Master never gets the picture's id. A No Ruleset party member's saved card, when the Game Master
looks it up, now also leaves out which file and picture the character came with.
