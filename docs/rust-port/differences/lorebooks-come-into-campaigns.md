# Bring in a lorebook and choose it for a campaign

- Part: Playing
- Why: a lorebook file was refused, and a character's own lorebook never reached a campaign.
- Test: `sylvia-owner/tests/imported_lore.rs`, `sylvia-agent/tests/opening_messages_vectors.rs`
  (`imported_lore_sits_only_in_its_own_section_after_its_framing`), the session `imported-lore` and
  `tests/frontend_lorebooks.browser.cjs`.

A lorebook from SillyTavern or Marinara Engine is previewed, named and saved to the player's
library. New Campaign offers lorebooks with the party, in a campaign with a ruleset and in one
without. The Game Master reads the chosen ones as reference from the player's import; characters
don't know what is in them, and they change no rule. A campaign with no lorebook sends the model
exactly what it sent before.

The Game Master's look-up of a No Ruleset party member's saved card no longer holds the card's
lorebook: it comes in with the campaign, when the player keeps it ticked.

`docs/reference/character-card-import.md` (Lorebooks) has the detail.
