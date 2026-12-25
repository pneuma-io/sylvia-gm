# An item is worn only as the armor it is

- Part: Rulesets, packages and other content
- Why: any carried item could be put on as any armor, such as travelling clothes as plate armor.
- Test: `a_known_item_is_worn_as_what_it_is` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

Putting on armor (`change_srd_equipment`) took the kind of armor it was told. Now an item the rules
know is worn as what it is: Leather Armor isn't plate, and a weapon or plain gear
(`definitions.srd_plain_gear`) isn't armor. An item the story made up is still the armor the Game
Master says it is. Armor a character already wears stays as it is.
