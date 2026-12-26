# New Campaign's last step names the companions

- Part: Playing
- Why: the last step said only how many companions were chosen ("Companions: 1"), so a player couldn't check
  who was coming without going back.
- Test: "New Campaign reaches Review in five pages" and "a character made in Builder from the party step comes
  back chosen and previewed" in `tests/frontend_new_campaign.browser.cjs`, and the Ready summary and No Ruleset
  tests in `tests/frontend_campaign_party.test.cjs`.

It now reads, for example, "Companions: Mara Flint, Oren Reed", with the names from the characters' own records,
or "Companions: None". It is the same with a Ruleset and without one.
