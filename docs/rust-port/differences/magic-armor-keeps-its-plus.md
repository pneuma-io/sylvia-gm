# Magic armor and Shields keep their plus

- Part: Rulesets, packages and other content
- Why: in 0.4.2 the Inventory panel's Shield button always puts on a plain Shield. A Shield the Game Master had put on
  with a plus loses it when the player takes it off and puts it on again, and a pack that holds only "+1 shield" has no
  button.
- Test: the plays in `crates/sylvia-owner/tests/magic_items/plus_armor.rs`, and `tests/frontend_character_equipment.test.cjs`.

Armor or a Shield called "+1 shield" or "Chain Mail +2" is now that item: its plus counts in Armor Class whenever it's
worn. The panel names the Shield it's about to put on or take off (*+1 Shield carried*), and puts on the best one in the
pack. A Shield or armor carried by its plain name and worn with a plus takes the plus into its name, so it keeps it. The
*Shield* card says *Magic shield: +1 Shield*.

Any other name stays as it was. A Shield with a name of its own ("Sentinel Shield") keeps the name and is shown by it: the
player can take it off with the button and put it back on as it was, with its plus.
