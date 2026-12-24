# An elf, gnome or tiefling saved without a lineage is asked for it at their next level

- Part: Rulesets, packages and other content
- Why: SRD Lite compared the sheet's species with `elf`, `gnome` and `tiefling` in lower case. On a sheet that says "Elf" it never noticed a missing spellcasting lineage, and it refused every cast, spell preparation and level-up once one was recorded.
- Test: `srd_lite_scenarios` `a_042_elf_without_a_lineage_is_asked_for_it_at_their_next_level`

The player sends the level-up card as usual. The level waits while Sylvia asks which lineage, its
spellcasting ability and, for a High Elf, the cantrip. For a companion the Game Master plays, Sylvia
chooses in the same turn. A species the rules don't know is asked nothing. Until the level-up, a
character without a lineage plays, casts and prepares as before, and the sheet's `species` text isn't
changed. `validate_srd_spell_grants` now reads the species through `srd_species_ids`.
