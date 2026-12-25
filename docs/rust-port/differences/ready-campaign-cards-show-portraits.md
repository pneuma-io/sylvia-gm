# Ready campaign cards show each character's portrait, and every character can be previewed

- Part: Playing
- Why: the cards on the Ready campaigns page showed initials for characters who have a portrait in play. The
  character an adventure brings with it had a line written into the code instead of their own, and no Character
  preview, so the guided lesson's request to open one couldn't be followed for them. The page also worked only
  with a list of exactly four campaigns.
- Test: `ready campaign cards show the portraits these characters have in play` in
  `tests/frontend_home.browser.cjs`, `a_ready_campaign_list_of_any_length_is_previewed_from_its_own_data` in
  `crates/sylvia-app/tests/audit_bundled_content.rs` and `crates/sylvia-owner/tests/campaign_portraits.rs`.

`ready_campaign_catalog` reads a character the adventure brings from the Character File in the Plan's own Setting,
the file a start uses, and names each member's shipped portrait and its frame. A character of a ruleset without
classes, levels or hit points has none on the card. Nothing here is sent to a model.
