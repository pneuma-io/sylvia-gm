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
| D30 | **Claude Code reuses its cache when Sylvia starts it afresh.** When a new Claude Code process takes over from one Sylvia had kept running (after player speech, when a kept process cannot take the next request, or after Sylvia restarts), it now replays the conversation exactly as the kept process sent it: the Game Master's earlier tool calls and tool searches with the signed reasoning markers the model returned for them, in their original order. The subscription's prompt cache then still applies. Readable reasoning is still never saved to the campaign journal, and reasoning is not replayed after the conversation's start changes. | 0.4.1 replayed those exchanges without the reasoning markers, and after a restart with their fields reordered, so a fresh process read the cache only up to the first of them and paid for the rest again (#220). | 72 |
| D32 | **Every model connection gives the Game Master the same kind of request.** In 0.4.1 only the Claude and ChatGPT subscriptions and the Claude API did; hosted APIs (OpenAI, OpenRouter, Gemini and others) and local model servers sent the whole conversation again with each request and a tool list that changed at every step. Now every connection sends the conversation as a record that grows at its end, which providers can cache, with one tool list for the session. Where the provider can't hold back a Ruleset's many mechanics itself, Sylvia lists them by name and gives the Game Master one when asked, unless the whole list is small next to the model's context window (under a tenth of it) or no bigger than that way of listing it. To go back for one model: Settings → its connection → Advanced model settings → Game Master context: Classic. | The 0.4.1 way left most of each request uncached and reshaped it every step, which costs players more and slows replies (#117). | 74 |
| D36 | **No reconnect flicker as a reply starts or ends.** A heartbeat or reconnect that reaches Sylvia just before a GM or Builder reply is admitted, or just after it has finished, is answered as "not started yet" or "ended" instead of being refused, so the page never shows Reconnecting… at the edges of a reply. A reconnect after the 30-second disconnect grace has run out is still refused. | 0.4.1 refused these and the page tried to reconnect (#785). | 78 |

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
| D31 | **A connection's model can choose its Game Master context.** Settings → the connection editor → Advanced model settings has "Game Master context: Standard (recommended) / Classic". Classic gives that model's sessions the request assembly of Sylvia 0.4.1's hosted connections: the whole conversation again with each request, and only the tools usable at that moment. | A way back for a model that copes badly with the Game Master's tools in the standard context, without an engineering setting (#117). | 73 |

## Builder

| | Change | Why | Record |
| --- | --- | --- | --- |
| D23 | **PDF sources' text is extracted by a different reader** (`pdf-extract`), so spacing, line breaks and reading order can differ; the same files are accepted and refused, with the same messages. | `pypdf` is Python. | 54 |
| D24 | **`search_files` patterns:** Python's own refusals keep their wording; a few constructs Python's `re` accepted (verbose mode, `\N{…}`, conditional groups, possessive repeats) are refused, and the model can rephrase. | The Rust regex engine has no spelling for them. | 49 |
| D25 | **Case-insensitive source search** no longer matches dotless `ı` or dotted `İ` with `I` or `i`; other folds still match. | Unicode simple case folding (`regex`). | T2 |
