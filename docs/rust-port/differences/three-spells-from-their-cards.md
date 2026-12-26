# Beacon of Hope, Freedom of Movement and Power Word Heal are cast from their cards

- Part: Playing
- Why: these three spells refused every cast from their cards (#1407).
- Test: `a_friend_takes_beacon_of_hope_freedom_of_movement_and_power_word_heal` and
  `a_prone_friend_who_has_not_acted_stands_after_power_word_heal`
  (`crates/sylvia-owner/tests/srd_lite_scenarios.rs`).

Beacon of Hope and Freedom of Movement asked how far away their area was, and neither has one. Only
Calm Emotions, which does, asks now. Power Word Heal asked for a record of the friend's Reaction, and a
friend who hasn't had a turn yet has none. Their Reaction is still theirs: the spell heals them and asks
whether they use it to stand up.
