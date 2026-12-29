# A character has only its own buttons

- Part: Playing
- Why: the Combat map offered everyone Fly, Climb and Bardic Inspiration, switched off, and a Healer's Kit nobody
  carried. Which class features a character has was guessed from the page's own hints.
- Test: `character_building_vectors` `every_class_has_its_own_buttons_and_no_others`,
  `a_speed_or_a_kit_the_character_gains_brings_its_button`, and `tests/frontend_owner_options.test.cjs`

SRD Lite's controls say who has them with `granted_when`: a class feature goes by the class level that gives it, Fly
and Climb by the character's Speeds and spells, the Healer's Kit by the inventory. Everyone may still swim, as
swimming needs no Swim Speed. A feature with counted uses stays on the tile that shows them.

A saved campaign keeps the rules it has, and the newest rules in the app answer for it who has a button.
