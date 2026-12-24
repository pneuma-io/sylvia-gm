# The level-up card lists every spell the level can bring

- Part: Rulesets, packages and other content
- Why: the card left out a Bard's Magical Secrets, which the rules already accepted from level 10. It also left out any spell a character's spellbook held when they gained a level in a second class that can learn it.
- Test: `srd_lite_scenarios` `the_level_up_card_lists_every_spell_the_level_can_bring`

`read_srd_advancement_options` now reads the wider lists from `srd_advancement_extra_spell_lists`, and
leaves out the spellbook's spells only for the class that writes in it.
