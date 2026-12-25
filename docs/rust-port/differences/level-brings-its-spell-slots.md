# A level taken from the player's choices brings its spell slots

- Part: Rulesets, packages and other content
- Why: the rules left the slots to the model. A level worked out from the choices gave none, and a Warlock's Short Rest was then refused because the slots didn't match the class table.
- Test: `character_building_vectors` `every_level_gives_the_printed_spell_slots`, `a_level_keeps_spent_slots_and_adds_up_two_spellcasting_classes`

`derive_srd_spell_slots` reads the printed tables, with levels in several spellcasting classes added
up. Spent slots stay spent. A saved character with more slots than the rules give keeps them; one
with fewer gets the rules' number at the next level.
