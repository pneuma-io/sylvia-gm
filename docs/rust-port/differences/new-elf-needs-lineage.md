# A new elf, gnome or tiefling needs a lineage, however the sheet writes the species

- Part: Rulesets, packages and other content
- Why: making an SRD Lite character compared the species with `elf`, `gnome` and `tiefling` in lower case. "Elf" with no lineage was accepted without a word, and "Elf" or "High Elf" with a lineage was refused.
- Test: `creation_lineage_vectors` `a_new_character_makes_its_species_choice`

The creation check now reads the species through `srd_species_ids`, the table the level-up and the
spells use. Characters already in a campaign stay as they are and are asked at their next level.
