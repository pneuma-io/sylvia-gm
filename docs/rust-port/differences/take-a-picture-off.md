# Take a character's picture off, and put it back

- Part: Settings and providers
- Why: a character brought in with a wrong picture kept it; the only way out was deleting the character.
- Test: `crates/sylvia-owner/tests/imported_portraits.rs`; `crates/sylvia-app/tests/import_review.rs`;
  `tests/frontend_character_picture.browser.cjs`.

"Remove picture" and "Put the picture back" stand beside a saved character in Settings, New Campaign and
Character chat, and the import list has a tick to leave the picture out. A saved character never changes, so the
choice is a file of its own (`character_pictures`): it is named after the character and says only `no picture`.
The picture is never touched. A copy the Builder makes from the character takes the choice along, and nothing of
it reaches a model.

Campaigns already started follow the choice. A No Ruleset campaign holds its characters with their ids; a new
campaign with a ruleset records the id beside the picture it already recorded (`pictured_character`), only for a
party member with an imported picture. The choice goes with the character, or with the last campaign that plays
them. Bringing the same character in again with its picture puts the picture back.

A campaign with a ruleset from before this, whose Character File has since been deleted, has no way back to its
character: it keeps showing the picture it recorded. The buttons are never inside a campaign.
