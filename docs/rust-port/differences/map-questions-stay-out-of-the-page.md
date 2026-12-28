# The page is no longer sent the saved record of what the rules asked the map

- Part: Playing
- Why: an action's saved result keeps the questions its rules asked of the map, for the audit, and the page was sent them with the result. No screen showed them.
- Test: `a_walks_map_record_stays_out_of_every_reply_to_the_page` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

The record (`spatial_evidence`) stays in the saved action, for the audit. Every reply's saved data goes
through `mapping_value` in `crates/sylvia-commands/src/owner_json.rs`, which now leaves the record out:
the chat's history, the story's cards, an action's receipt, the action queue and the actions and events
of a campaign's snapshot, for the app, the browser page and the Combat Lab. The Game Master's copy already left it out.
