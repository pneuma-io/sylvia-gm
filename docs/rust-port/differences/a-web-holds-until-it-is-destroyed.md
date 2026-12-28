# A web holds until it is destroyed

- Part: Rulesets, packages and other content
- Why: a Giant Spider's Web and an Ettercap's Web Strand were refused, because nothing could be held by a thing
  that is attacked to free it.
- Test: `a_web_holds_until_it_is_destroyed`, `a_web_is_cut_once_the_fight_is_over` and
  `a_web_still_holds_when_the_campaign_is_opened_again` in
  `crates/sylvia-owner/tests/srd_lite_scenarios/creature_entries.rs`.

- A failed save against either makes the target Restrained, and the card says until when: "Restrained until the web is
  destroyed (Armor Class 10, 5 Hit Points)".
- The web takes attacks with the Armor Class, Hit Points, Vulnerability and Immunities the book prints. Whoever is held
  can attack it too, with the Disadvantage Restrained gives. At 0 Hit Points it's gone and its target is free.
- It takes no turn. It lies on the Combat map in the place of whoever it holds, under them, so distance and sight are the
  map's. The Game Master is told its name.
- When the fight ends, nobody stays in a web.
