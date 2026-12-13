# Harness gates and radical simplification: outcome (#789, #744)

**Before:** main `6cba9513` (8 Dec 2026), the commit the review was measured on. Ratchet counts are from A1's first baseline (`33ffed0d`).
**After:** main `55b82973` (13 Dec 2026), with every #789 and #744 code change merged (the last, C8's #915).
**Status:** supporting evidence. It records what the two issues changed and what is left; it selects no new work.

## What was asked

- **#789:** find where Sylvia gives up and the leading agent harnesses (Claude Code, Codex, OpenCode, Cline) don't, and make the harness send, recover and retry instead; adopt lint rules written for AI-maintained code; cut comments that only narrate or repeat.
- **#744:** question every big abstraction, cut branches and lines 2–4x, use strict types and discriminated unions, and compare our lint setup with poteto's pstack rules.

The review behind both (8 Dec, agreed with the coordinator; Daniel decided to remove the "Classic" context and pulled Prettier and `cargo xtask audit` into 0.4.2) proposed lanes A (rules and tools), B (the GM turn and its gates) and C (crate by crate). Every lane was delivered as small pull requests with the recorded sessions and vectors as the safety net.

## Measured: size, branches and Python shape

Rust figures are non-test code, counted the same way at both commits (`#[cfg(test)]` items, `tests/` folders and `tests.rs` files count as test lines). Comment lines start with `//`. "Python-mapped files" are source files whose opening comments name the Python module they were copied from.

| Area | Code lines | Change | Comment lines | Change | `if` | match arms | Python-mapped files | Test lines |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| sylvia-app | 38,963 → 39,366 | +1% | 3,574 → 2,784 | -22% | 2,389 → 2,425 | 1,870 → 1,869 | 83 → 0 | 26,218 → 26,420 |
| sylvia-agent | 32,745 → 32,964 | +1% | 3,564 → 3,081 | -14% | 2,084 → 2,099 | 1,689 → 1,710 | 81 → 0 | 14,241 → 16,783 |
| sylvia-store | 27,651 → 27,456 | -1% | 2,553 → 1,887 | -26% | 1,564 → 1,554 | 1,060 → 1,047 | 68 → 0 | 5,134 → 5,140 |
| sylvia-owner | 25,175 → 25,856 | +3% | 3,378 → 2,878 | -15% | 1,386 → 1,368 | 1,171 → 1,229 | 77 → 4 | 12,758 → 15,334 |
| sylvia-provider | 24,797 → 24,855 | +0% | 3,216 → 3,187 | -1% | 1,650 → 1,609 | 1,651 → 1,570 | 68 → 31 | 13,950 → 15,049 |
| sylvia-engine | 17,668 → 17,932 | +1% | 1,559 → 1,174 | -25% | 1,295 → 1,299 | 1,551 → 1,588 | 47 → 3 | 3,108 → 3,756 |
| sylvia-domain | 11,838 → 11,914 | +1% | 1,227 → 1,086 | -11% | 861 → 865 | 575 → 576 | 38 → 3 | 3,912 → 4,130 |
| xtask | 9,015 → 10,110 | +12% | 748 → 858 | +15% | 620 → 697 | 320 → 376 | 6 → 0 | 1,161 → 1,371 |
| src-tauri/src | 7,908 → 7,539 | -5% | 265 → 263 | -1% | 398 → 401 | 111 → 109 | 0 → 0 | 881 → 752 |
| sylvia-base | 4,886 → 4,027 | -18% | 831 → 671 | -19% | 415 → 348 | 445 → 371 | 15 → 0 | 1,758 → 1,767 |
| sylvia-compare | 3,687 → 4,218 | +14% | 616 → 731 | +19% | 245 → 284 | 236 → 268 | 4 → 0 | 962 → 1,197 |
| sylvia-update-signing | 289 → 290 | +0% | 55 → 53 | -4% | 14 → 14 | 0 → 0 | 0 → 0 | 130 → 143 |
| **Rust total** | **204,622 → 206,527** | **+1%** | **21,586 → 18,653** | **-14%** | **12,921 → 12,963** | **10,679 → 10,713** | **487 → 41** | **84,213 → 91,842** |
| frontend (page scripts) | 20,071 → 28,197 | +40% | 1,620 → 3,708 | +129% | 2,257 → 2,349 | – | – | – |

The frontend grew for two reasons, neither of them new behaviour:
- Prettier (A4, #803) rewrapped every page script at 120 columns: +6,860 lines in one formatting-only commit.
- Strict types (A2 and C5) added about 2,800 lines, mostly JSDoc types, and that is where the comment lines went up.

## Measured: the ratchet

`cargo xtask ratchet` counts, per area, from A1's baseline to now. The ratchet's `lint-allows` and `unchecked-scripts` measures reached zero and were replaced by lints in C9 (#912): clippy's `allow_attributes` and `allow_attributes_without_reason`, and `checkJs: true` for every page script.

| Area | Python comments | History comments | Name-only docs | JSON maps | Python error names |
| --- | ---: | ---: | ---: | ---: | ---: |
| sylvia-app | 1,205 → 0 | 180 → 0 | 318 → 1 | 1,860 → 1,853 | 3 → 2 |
| sylvia-agent | 1,087 → 310 | 110 → 39 | 346 → 12 | 1,769 → 1,684 | 121 → 101 |
| sylvia-store | 837 → 0 | 53 → 0 | 345 → 0 | 574 → 569 | 10 → 10 |
| sylvia-owner | 772 → 23 | 188 → 1 | 278 → 6 | 825 → 720 | 62 → 30 |
| sylvia-provider | 918 → 485 | 195 → 147 | 252 → 107 | 559 → 558 | 3 → 2 |
| sylvia-engine | 549 → 87 | 26 → 15 | 310 → 3 | 190 → 189 | 1 → 1 |
| sylvia-domain | 358 → 77 | 28 → 12 | 149 → 4 | 367 → 365 | 1 → 1 |
| xtask | 22 → 3 | 11 → 0 | 5 → 0 | 5 → 5 | – |
| src-tauri/src | – | 10 → 0 | – | – | – |
| sylvia-base | 120 → 0 | 24 → 9 | 27 → 4 | 12 → 12 | 4 → 4 |
| sylvia-compare | 26 → 0 | 8 → 1 | 1 → 1 | 81 → 81 | – |
| sylvia-update-signing | – | 1 → 0 | – | – | – |
| src-tauri/frontend | – | 34 → 1 | – | – | – |
| tests | 18 → 12 | 41 → 0 | – | – | – |
| **Total** | **5,912 → 997** | **909 → 225** | **2,031 → 138** | **6,242 → 6,036** | **205 → 151** |

## Against the target

**2–4x was not reached.** Rust code is about the same size: +1% (204,622 → 206,527 lines) over the whole workspace. The review expected 2–3x in the GM turn, owner commands and provider plumbing, and about 1.5–2x overall. B1, the pilot, measured −3% code and −19% comments in `provider_turn/`, and the later lanes found the same pattern:
- **Restructuring didn't shrink the code.** Typed states, enums and parameter structs replaced loose maps and string tags, but each new type brought its own definitions and conversions. The recorded sessions pin every reply byte by byte, so behaviour-preserving rewrites kept the same cases.
- **The gate removals added code.** Asking the player instead of ending the turn (B2, B3), queueing messages while the GM works, Retry and Discard in place, and longer retries (A3) are new behaviour with their own tests.
- **New tools and checks added code.** xtask gained the ratchet, `deps`, `affected`, `audit`, `owner-features` and doc-id checks. sylvia-compare gained session features the new recordings needed.

**What did shrink:**
- comment lines, by 14% (21,586 → 18,653 lines);
- Python-mapped files, from 487 to 41;
- Python comments, from 5,912 to 997;
- name-only docs, from 2,031 to 138;
- history comments, from 909 to 225.

**What changed shape** (the review's §6.2 verdicts):

| Abstraction | Outcome |
| --- | --- |
| GM turn state (`turn_locals!`, ~120 slots) | **Rewritten** (B1, #831). The Python-shaped slots became plain fields, and the flags are grouped in `TurnObligations` and `TurnProgress`. One mistake count replaced six correction counters, with a proptest model of the count (`tests/turn_mistakes.rs`). The planned `TurnPhase` enum wasn't built: the obligations are independent and several hold at once, so one phase can't stand for them. |
| Two GM context paths | **"Classic" removed** (B4a #840, B4b #843), as Daniel chose. |
| Owner command dispatch | **Typed** (C1): a `Method` enum and typed parameters replace the command registry, `Status::Pending` and hand-rolled readers. |
| Owner ↔ agent ports | **Kept.** The vector stand-ins are real second implementations, so the traits earn their place. |
| httpx/urllib copies | **Replaced by crates** (C2 #846): proxies through hyper-util's matcher, Retry-After through `httpdate`. Each departure is a named row (93, 94). |
| Claude and ChatGPT modules | **Merged by job** (C2 #851): `claude::{transcript, process, install}` and `chatgpt::{thread, process, account}`. |
| Store recovery and continuity | **Typed rows and enums** (C7 #905, #906); formats and hashes unchanged. |
| App authority and tool results | **Typed** (C3, #882–#897): `ContentKind` for message content, `ControlKind` and typed player controls (checks, queries, calculations, map previews, confirmation, response policy) instead of `JsonMap`s re-read after validation, a `Renderer` enum for panel renderers, and one shared copy of the refusal helpers in place of 28. Builder's replies are built in the agent. The JSON the app writes and returns is unchanged, byte for byte. |
| Engine and domain | **Comments, enums and properties** (C6). The domain's JSON maps stay, because its fixed-shape builders produce the hashed, stored form. |
| Desktop update, dictation | **Kept**, comments only, as planned. |
| Frontend | **Strict tsc on every page script** (A2, C5) with the shared `JsonRecord` type; ESLint and Prettier in check.sh. |
| Tests that pin internals | **Deleted where found** (C8): small yields, because each crate lane had already pruned. |

**Gates (#789).** Every harness limit is now registered with its reason and a leading harness that does the same (`docs/architecture/harness-limits.md`, contract §9.4), and `cargo xtask ratchet` fails on an unregistered one. The model's mistakes go back to the model, and a turn that is really stuck asks the player (B1, B2). GM messages queue while the GM works. The Builder asks before it stops (B3). Retries and timeouts follow the cited harness figures (A3). The live 8-turn run before and after B1 and B3 is on #789.

**Lint rules.** pstack is principles and skills, not a lint config. Its rules were mapped to things a tool checks, listed in AGENTS.md's "Rules and what enforces them" table:
- clippy settings and `#[expect(lint, reason)]`, with `unreachable_pub` in every library crate;
- the ratchet;
- strict tsc and ESLint;
- `cargo xtask deps` for crate boundaries;
- proptest where a lane rewrote a parser or the turn's mistake count (sylvia-agent, -engine and -provider).

## Left from the plan

- **Typing the ledger's context owner** (C9's optional item): not done. The owner is whatever map the campaign declares, so a type would only rename the untyped map. The coordinator agreed (13 Dec).
- **The remaining ratchet counts:** Python comments, history comments, name-only docs, JSON maps and Python error names. They are above zero and can only fall. Most of the Python comments left are in sylvia-provider's wire code, which quotes the SDK behaviour it reproduces, and in sylvia-agent. Most of the JSON maps are in sylvia-app and sylvia-agent, where tool arguments and replies are still JSON objects.
- **A `TurnPhase` enum and a state-machine test of it** (B1's plan): replaced by grouped obligation fields and a model test of the mistake count, for the reason in the table above.
- **SylviaBench before and after B1** couldn't run (sylviabench#9). A live 8-turn campaign on the Claude Code route, before and after, took its place, as the coordinator agreed.
- **Later, as agreed on 8 Dec:**
  - cargo-fuzz;
  - a second mutation sample (sylvia-engine);
  - a seeded fault-plan sweep on boat.dev;
  - a working saved boat.dev image;
  - `cargo audit` inside check.sh (A5 made it a report, `cargo xtask audit`, run per release candidate);
  - whether Tauri's updater replaces the desktop update (a 0.5 question).
- **Not adopted:** a syn codemod pass, cargo-udeps, cargo-deny, TLA+, Lean/Coq, Z3, feature flags and the `tracing` crate, for the reasons in the review.

## Reproducing the counts

The size table came from a counting script run on `git archive` of each commit. The script and its JSON outputs are kept with the lane's report in `pneuma-io/project-work-reports` (`Sylvia-GM/`), not in this repository. The ratchet table is `xtask/ratchet.txt` at the two commits.
