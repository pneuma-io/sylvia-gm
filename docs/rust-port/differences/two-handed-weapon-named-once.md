# A weapon held in both hands is named once

- Part: Playing
- Why: the Character panel named a longbow "longbow / longbow", which reads as two bows. A weapon
  held in both hands is saved in each hand, and the panel named each hand.
- Test: "The Character panel names a weapon held in both hands once, and two weapons twice" in
  `tests/frontend_character_equipment.test.cjs`.

Two copies of the same weapon, such as two daggers, are still named twice. The panel tells the two
cases apart by the copy recorded for each hand. When none is recorded, it is one weapon if it takes or
allows both hands, or if only one is carried (`heldWeapons` in `game-panels.js`). The Inventory
panel's hand choices use the same rule for the copies.
