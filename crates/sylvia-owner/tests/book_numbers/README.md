# Book numbers

What the System Reference Document 5.2.1 says each class feature does, level 1 to 20, as worked cases with inputs and expected results. One file per class, for the tests to hold the game to, and `general-rules.json` for rules that change what many features do, such as Resistance and falling.

- `expected` is always the book's answer. Where SRD Lite says it differs, the case also has `srd_lite`: what SRD Lite says, and where it says so.
- `uses_left` is how many uses remain (in `inputs`, before what the case describes; in `expected`, after it). `uses_total` is how many there are when none are spent.
- Labels (`basis`): **stated**, the book says it; **derived**, it follows from the book's general rules or a spell's text; **ruled**, the book leaves it open and the project decided.
- A builder kept outside this repository makes these files. Don't edit them by hand.
- The differences may not be complete: `runtime/ruleset.yaml`, `support/gameplay-resolution.json`, `support/private-tool-descriptions.json` and `content/character-creation-state.json` in `rulesets/srd-lite` were not read for them.

## How complete it is

| File | Entries | Cases | Stated | Derived | Ruled | Entries checked | Clauses checked | Clauses with no case yet |
|---|---|---|---|---|---|---|---|---|
| Barbarian | 24 | 165 | 117 | 47 | 1 | 21 | 115 | 0 |
| Bard | 16 | 101 | 73 | 28 | 0 | 13 | 73 | 0 |
| Cleric | 16 | 131 | 95 | 36 | 0 | 13 | 89 | 0 |
| Druid | 18 | 148 | 113 | 34 | 1 | 15 | 115 | 0 |
| Fighter | 21 | 128 | 73 | 51 | 4 | 18 | 67 | 0 |
| Monk | 26 | 147 | 108 | 37 | 2 | 23 | 126 | 0 |
| Paladin | 22 | 140 | 97 | 43 | 0 | 19 | 103 | 0 |
| Ranger | 22 | 115 | 81 | 33 | 1 | 19 | 83 | 0 |
| Rogue | 23 | 162 | 81 | 72 | 9 | 20 | 94 | 0 |
| Sorcerer | 15 | 118 | 93 | 25 | 0 | 12 | 88 | 0 |
| Warlock | 14 | 158 | 129 | 29 | 0 | 11 | 123 | 0 |
| Wizard | 15 | 100 | 72 | 25 | 3 | 12 | 76 | 0 |
| **All classes** | 232 | 1613 | 1132 | 460 | 21 | 196 | 1152 | 0 |
| General rules | 17 | 42 | 18 | 24 | 0 | – | – | – |

A second reader listed every clause of 196 entries from the book and looked for a case that tests each one. The other 36 are entries every class repeats, such as Ability Score Improvement. Every clause that had no case now has one; the last column is counted by the author, not the second reader. The check is a person's judgement, so passing every case doesn't prove a feature complete.

Source: System Reference Document 5.2.1, sha256 `8974902d109d6e63672d7c490bde9ccf052410503d9cfa768237154fbc5e3d87`.

This work includes material from the System Reference Document 5.2.1 ("SRD 5.2.1") by Wizards of the Coast LLC, available at https://www.dndbeyond.com/srd. The SRD 5.2.1 is licensed under the Creative Commons Attribution 4.0 International License, available at https://creativecommons.org/licenses/by/4.0/legalcode.
