# Intended differences from 0.4.1

Sylvia GM 0.4.2 is the Rust rewrite. Saved campaigns, rules and dice behave as in 0.4.1: saves
written by 0.4.1 open unchanged, the canonical bytes that saves and packages are hashed by are
the same, and seeded dice give the same rolls. This file lists every change a player or an
author can notice, with why it was made. The release notes link here.

Each row names its detailed record in `ledger/port-differences.md` (the code, the old and new
behaviour exactly, and the tests). That file also keeps the port's differences that nobody using
Sylvia can observe, such as the order of headers on the wire or which internal error class a
damaged record raises.

A pull request that changes what players or authors see adds its row here, with its reason and
its test, and its detail to the record if it needs more than a line.

## Playing

| | Change | Why | Record |
| --- | --- | --- | --- |
| D1 | **Model ratings no longer gate anything.** Starting a campaign or handing a Builder campaign to the GM never asks for a go-ahead because of a model's rating, and the `model_guidance` command is gone. | The rating notices were removed from play (#258), so the go-ahead was being sent on the player's behalf (#561). | 66 |
| D2 | **No "next reply only" model or effort.** A chat's model and effort are set for the chat; `/model … --once` is refused. A next-reply choice saved by 0.4.1 applies to one more reply and is then cleared. | Players change a setting and change it back instead (#604, #605). | 64, 65 |
| D3 | **A connection failure's advice fits the connection.** A local model server keeps 0.4.1's "check … whether your local model server is running"; ChatGPT and Claude subscriptions and hosted APIs now say "Check your network and this connection's settings in Settings". | Subscription players have no local server (#261). | 59 |
| D4 | **A rate limit's retry delay** is written with up to six significant digits (`30`, `1.5`, `2.33333`), the same for every delay from 0.0001 s up. | One rule for the number players read. | T7 |
| D5 | **Fixes to stopped and redirected turns:** a campaign whose stopped turn was resolved by its own action opens again; a redirected turn that reaches a player choice no longer fails; a failed storage read during `/compact` no longer leaves the chat refusing work until restart. | Bugs players hit in 0.4.1 (#467, #696, #496). | 60, 61, 63 |
| D6 | **Purging a recovered campaign from Trash completes.** | It rolled back and stayed in Trash for good (#380). | 62 |
| D7 | **Sylvia starts with its data folder on overlayfs** (a live USB session, a container). | 0.4.1 refused to start there (#612). | 57 |
| D8 | **HTTPS works behind antivirus that scans it.** Model connections, updates and the dictation model download trust the roots installed on the machine (Windows checks them itself; Linux uses the system store). `SSL_CERT_FILE` and `SSL_CERT_DIR` still apply to model connections. | Antivirus with its own root (Avast, AVG, Kaspersky, ESET, Bitdefender and others) broke every model call in 0.4.1 (#673). | U4, U12 |
| D9 | **Microphones are listed once each, by their Windows name.** A microphone chosen under 0.4.1's MME, DirectSound or WASAPI entries stays chosen; one chosen under a WDM-KS entry has to be chosen again. | The Rust build reads microphones through Windows' own audio mixer (WASAPI), without PortAudio. | 38 |
| D26 | **ChatGPT keeps its conversation going after a plain-text reply.** When the Game Master answers in prose on the ChatGPT subscription and Sylvia carries on in the same turn (a correction asking for a tool call, for example), the next request continues the same ChatGPT thread instead of starting a new one, so it reuses the cached conversation: quicker, and lighter on the subscription's usage. | 0.4.1 dropped the thread after every prose reply, so the next request sent the whole conversation again uncached (#228). | 71 |
| D27 | **A tool call a model writes as text is read as the call.** When Sylvia needs a tool call and the model's whole reply is one JSON object naming a tool it offered (`{"name": ..., "arguments": {...}}`, optionally in a ```json fence), on any tool list, it is run as that call, with the usual checks. Other text stays prose. | Small local models often write calls this way, so their turns failed with "Provider repeatedly returned prose where a tool call was required" (#231). | 68 |
| D35 | **Distances on a battle map count grid squares, diagonals included** (SRD Lite 0.3.30). A creature in a diagonal neighbouring square is within 5 ft, so diagonal melee attacks and touch spells (Cure Wounds, Inflict Wounds) work, and a 10-ft reach covers two diagonal squares. Spell ranges count squares the same way, so a long diagonal range reaches further than a straight-line measure would: a target 30 squares away diagonally is 150 ft, where it was 212 ft. Senses and spell ranges between two bodies count squares too: Message, Detect Thoughts, Arcane Eye's darkvision, Etherealness's sight into the Material Plane, Dispel Magic on a creature or object, Spell Ward, Simulacrum, Magic Jar, Mage Hand, Faithful Hound and reasserting control of undead. So do ranges to a chosen point (where Sleep, Fire Storm, Delayed Blast Fireball, Mass Cure Wounds or a summoned creature goes, a dispelled effect's point) and how far something teleports or moves (Misty Step and the fey steed's step in a fight, Mage Hand, Arcane Eye). An area's own radius stays a straight line from its centre. A creature the GM places with a round footprint measures from the edge of its space, like a square one; 0.4.1 measured it from its centre, so a Medium creature with a round footprint was 2.5 ft further away than a square one in the same place. | SRD 5.2.1 counts a diagonal square on a grid as 5 ft. 0.4.1 measured touch and spell range centre to centre and some reach checks by the straight-line gap, so diagonal melee and touch were refused (#736); touch, melee and range now follow one rule. | #736; the SRD Lite scenarios `a_diagonal_neighbour_is_within_a_five_foot_bite`, `a_diagonal_neighbour_is_within_touch`, `two_diagonal_squares_are_within_a_ten_foot_reach`, `a_dagger_reaches_a_diagonal_neighbour`, `a_thrown_dagger_reaches_its_long_range_diagonally`, `a_dagger_reaches_the_edge_of_a_circle_footprint`, `sleep_reaches_a_point_at_its_range_diagonally` |

## Rulesets, packages and other content

| | Change | Why | Record |
| --- | --- | --- | --- |
| D10 | **YAML dates, binary data, sets, omaps and pairs are refused** in package runtimes and Ruleset sources, with a message naming the tag ("Sylvia does not read a date or time (timestamp) from YAML; quote the value to keep it as text"). An unquoted date such as `2026-01-01` is such a value. | No Sylvia value can hold them; quoting keeps the text. No shipped file has one. | Y2 |
| D11 | **YAML error messages are libyaml's** for Ruleset sources and settings files too, as they always were for package runtimes (`did not find expected ',' or ']'`), without the caret line; a tab after a value is read. | One YAML reader for every file. Every shipped and test file reads to the same values. | Y1 |
| D12 | **Values of the wrong type are refused** in saved records, archives, packages and requests, where 0.4.1 sometimes accepted them by Python's rules (`true == 1`, `1 == 1.0`, `"8"` read as 8, a text iterated as a list). In Ruleset checks a number, `0` included, now counts as set; `1`, `1.0` and `true` differ in `enum` and `const` checks; a format version must be the integer itself. | Sylvia writes every value with the right type; a wrongly typed value is damaged or hand-made, and accepting it by accident hid mistakes. | the "Value parsing" rows (VS1 to VPR10), in particular VE2, VE3, VP4, VD9 |
| D13 | **Integers beyond the 64-bit range are refused**, in JSON, YAML, dice text and Ruleset expressions, with "integer result exceeds the supported 64-bit range". So are JSON `NaN` and `Infinity`, JSON nested 128 or more levels deep, and text holding a lone surrogate. | Such values could not be stored or hashed unchanged. No shipped content comes near them. | 1 to 5, 9, J1 |
| D14 | **Ruleset expressions:** a negative number to a fractional power is refused ("complex results are not supported"); repeating a list past 67 million items is a memory error; a long list that can't be ordered may name different types in its error; `__doc__` and other dunder attributes are `None`. Float `sum()` gives the same result on Windows as on Linux. | No complex numbers in Sylvia's values; 0.4.1's results here varied by platform or by run. | 16 to 20, 41, T5 |
| D15 | **Ruleset checks** validate an aliased branch like a written-out copy, refuse self-referencing YAML before validating, and name the alphabetically first "Did you mean …?" suggestion and finding where 0.4.1's order varied between runs. | Stricter only for files that were already invalid, and reproducible. | 22 to 25, 27, 47, 53 |
| D16 | **Content patterns and identifiers use newer Unicode.** Letters added since Unicode 15.0, and combining vowel signs, count as parts of names and words; case-insensitive matching follows Rust's Unicode case folding. Whitespace and digits read as before. | Rust's maintained Unicode support replaces copied 2022 tables. | T1, T3 |
| D17 | **A saved Plan's title is kept as written**, backslashes included (`\n` stays `\n`). | 0.4.1 read it as a regular-expression replacement, so `\q` was refused and `\n` became a line break. | T4 |
| D18 | **A package manifest's byte count** past 2^63 is refused when the manifest is read, inside the same "Package archive admission failed". | Sizes are 64-bit; archives are limited to 64 MiB anyway. | 9 |
| D34 | **A package runtime may hold up to 600,000 values** once its parameter declarations are expanded, where 0.4.1 refused more than 501,000 ("Package runtime has too many nodes", or "YAML expansion exceeds the supported node limit" before expansion). | SRD Lite has reached 499,957 with the 0.4.2 rules work, and its measured-facts and grid-distance changes go further. The limit guards against broken or hostile packages, and 600,000 leaves room to grow. | 76 |

## Settings and providers

| | Change | Why | Record |
| --- | --- | --- | --- |
| D19 | **The provider settings page opens with an unreadable saved model.** A model holding a value Sylvia can't read (an unquoted date) is left out and listed with a message naming the field; the rest of the file still reads. | A hand edit should not hide every provider (#674). | Y3 |
| D20 | **Unusual URLs are refused where they could reach another host:** a provider base URL with spaces, backslashes, percent-escaped or non-ASCII host names, or a port that isn't a number; a character asset reference with a backslash or look-alike characters; a ChatGPT sign-in link with spaces or user information. Non-ASCII provider hosts are refused when the provider is built; their `xn--` form works. | The URL checked must be the URL requested (#627). | 12, U2 to U4, U6 to U11 |
| D21 | **A hand-edited `config.yaml` with YAML anchors** reads each alias as its own copy, and one that contains itself is refused at once. | Settings are edited as plain trees; Sylvia writes none. | 13 |
| D22 | **`sylvia-gm-owner claude-settings`** replaces `python -m sylvia_gm.config.claude_settings`: same options, output and exit codes, under the new name. | The Rust owner is one program. | 51 |

## Builder

| | Change | Why | Record |
| --- | --- | --- | --- |
| D23 | **PDF sources' text is extracted by a different reader** (`pdf-extract`), so spacing, line breaks and reading order can differ; the same files are accepted and refused, with the same messages. | `pypdf` is Python. | 54 |
| D24 | **`search_files` patterns:** Python's own refusals keep their wording; a few constructs Python's `re` accepted (verbose mode, `\N{…}`, conditional groups, possessive repeats) are refused, and the model can rephrase. | The Rust regex engine has no spelling for them. | 49 |
| D25 | **Case-insensitive source search** no longer matches dotless `ı` or dotted `İ` with `I` or `i`; other folds still match. | Unicode simple case folding (`regex`). | T2 |
