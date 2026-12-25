# A campaign without a Setting shows no line under its title in play

- Part: Playing
- Why: "No campaign setting" told a player nothing they could use, and read as if something were missing.
- Test: `tests/frontend_campaign_party.test.cjs`

During play the line under the campaign's title names its Campaign Setting. Without one the line is
left out. The campaign list and drafts keep their wording.
