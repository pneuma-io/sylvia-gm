# A creature's bite, breath or claw does all its stat block says, by the rules

- Part: Rulesets, packages and other content
- Why: a wolf's bite dealt its damage and nothing else. Whether the target fell Prone, whether a breath
  was saved against, and when a poison ended were left to the Game Master's words, or left out.
- Test: `a_wolfs_bite_knocks_its_target_down`, `a_ghoul_bites_with_two_kinds_of_damage_and_its_claw_paralyzes`,
  `a_breath_burns_a_cone_and_never_tells_of_a_hidden_creature_in_it` and the others in
  `crates/sylvia-owner/tests/srd_lite_scenarios/creature_entries.rs`.

A creature prepared from the book, or whose name is a book creature's, has its stat block's entries:

- A hit rolls its second kind of damage, any save, and the condition, push or lowered Hit Point maximum
  that comes with it. The attack's own card says so beside "What the hit does".
- An entry that is no attack roll, such as Fire Breath or a lion's Roar, is `resolve_srd_creature_effect`:
  each target's save, damage and condition on one card. A creature the player can't see isn't on it.
- A condition ends when the entry says: at a turn's start or end, after a save, with the grapple that
  holds it, or after its time.
- A creature immune to a condition never gets it.
- A charge counts the ground covered this turn. Standing up, crawling and Difficult Terrain spend movement
  and cover no more ground.
- Pack Tactics gives Advantage while an ally that isn't Incapacitated is within 5 feet of the target.
- A breath that recharges is rolled for at the start of the creature's turn; an entry with uses per day
  runs out.

A trap, or a creature of a Plan's own, has no stat block to read. The Game Master gives the same facts
once, within bounds, and the rules carry them out.

What the rules can't carry out yet is listed in `docs/design/creature-entries-not-built.md`. Using such
an entry is refused, and nothing is narrated in its place.

The data is `creature_entries` in `rulesets/srd-lite/runtime/ruleset.yaml`, written from the book's own
text by `cargo xtask srd-lite creatures`.
