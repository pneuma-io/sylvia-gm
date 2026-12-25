# Book numbers

What the System Reference Document 5.2.1 says each class feature does, level 1 to 20, as worked cases with inputs and expected results. One file per class, for the tests to hold the game to.

- `expected` is always the book's answer. Where SRD Lite says it differs, the case also has `srd_lite`: what SRD Lite says, and where it says so.
- `uses_left` is how many uses remain (in `inputs`, before what the case describes; in `expected`, after it). `uses_total` is how many there are when none are spent.
- Labels (`basis`): **stated**, the book says it; **derived**, it follows from the book's general rules or a spell's text; **ruled**, the book leaves it open and the project decided.
- A builder kept outside this repository makes these files. Don't edit them by hand.
- The differences may not be complete: `runtime/ruleset.yaml`, `support/gameplay-resolution.json`, `support/private-tool-descriptions.json` and `content/character-creation-state.json` in `rulesets/srd-lite` were not read for them.

## How complete it is

| Class | Features | Cases | Stated | Derived | Ruled | Features checked | Clauses checked |
|---|---|---|---|---|---|---|---|
| Barbarian | 24 | 133 | 91 | 41 | 1 | 4 | 19 |
| Bard | 16 | 79 | 54 | 25 | 0 | 3 | 19 |
| Cleric | 16 | 97 | 69 | 28 | 0 | 3 | 31 |
| Druid | 18 | 102 | 74 | 27 | 1 | 3 | 9 |
| Fighter | 21 | 119 | 65 | 50 | 4 | 4 | 11 |
| Monk | 26 | 119 | 83 | 34 | 2 | 5 | 29 |
| Paladin | 22 | 101 | 67 | 34 | 0 | 4 | 13 |
| Ranger | 22 | 89 | 60 | 28 | 1 | 4 | 12 |
| Rogue | 23 | 148 | 69 | 70 | 9 | 4 | 13 |
| Sorcerer | 15 | 90 | 67 | 23 | 0 | 2 | 8 |
| Warlock | 14 | 93 | 69 | 24 | 0 | 2 | 11 |
| Wizard | 15 | 82 | 57 | 22 | 3 | 2 | 26 |
| **All** | 232 | 1252 | 825 | 406 | 21 | 40 | 201 |

Every class feature has cases, but not yet for every clause of its text. For the "checked" columns a second reader listed each clause from the book and looked for a case that tests it. No class is fully checked yet. Some clauses still have no case, so passing every case doesn't prove a feature complete.

Source: System Reference Document 5.2.1, sha256 `8974902d109d6e63672d7c490bde9ccf052410503d9cfa768237154fbc5e3d87`.

This work includes material from the System Reference Document 5.2.1 ("SRD 5.2.1") by Wizards of the Coast LLC, available at https://www.dndbeyond.com/srd. The SRD 5.2.1 is licensed under the Creative Commons Attribution 4.0 International License, available at https://creativecommons.org/licenses/by/4.0/legalcode.
