# A Harpy's song draws whoever hears it to her

- Part: Rulesets, packages and other content
- Why: a Harpy's Luring Song was refused, because nothing in the rules walked a creature toward another on its turn and
  no stat block entry needed Concentration.
- Test: `a_harpys_song_draws_its_target_to_her`, `a_harpys_song_leads_round_a_wall`,
  `a_blow_from_anything_but_the_harpy_brings_a_save_against_her_song`, `a_harpys_song_ends_with_her_concentration`,
  `a_harpys_target_saves_before_it_walks_into_a_swarm`,
  `a_step_that_ends_just_inside_a_swarm_is_taken` and `a_harpys_target_walks_on_after_an_opportunity_attack` in
  `crates/sylvia-owner/tests/srd_lite_scenarios/creature_entries.rs`.

- Each Humanoid and Giant within 300 feet who fails the save is Charmed and Incapacitated until the song ends. The song
  lasts while the Harpy concentrates on it.
- At the start of its turn the target walks toward the Harpy by the straightest free way, as far as its movement goes, and
  stops beside her. The card of that turn says how far. It goes round a wall, and an Opportunity Attack holds it up but
  doesn't stop it.
- It saves again at the end of each of its turns, before ground that would hurt it, and when anything but the Harpy hurts
  it. A save ends the song for it, and that Harpy's song does nothing to it for 24 hours.
- Whoever one Harpy's song holds doesn't hear another's.
- A creature that runs from Turn Undead uses the same rules to find and walk its way as before.
