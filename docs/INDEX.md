# Sylvia GM Documentation Authority Index

> **Status:** Active authority map
>
> **Last authority update:** 2026-11-11

This is the sole human-maintained map of repository documents that may direct Sylvia GM operation
or implementation. Dot Desk (formerly Project Desk) is Wan's current planning and decision source; the contracts below
are synchronized implementation guidance. Amend existing Dot Desk decisions when choices change,
preserving history rather than adding competing current instructions.
[`AUTHORITY.json`](AUTHORITY.json) is its machine-readable mirror and must not add policy.

## Authority order

When active authorities appear to conflict, use this order:

1. the latest direct human selection in the current task;
2. the active product contract;
3. the active architecture contract;
4. the active development process;
5. the active plan for status, sequence, and current acceptance;
6. live code and tests as implementation evidence, never automatic product authority.

`CONTEXT.md` controls terminology only. Product behavior and architecture mechanisms remain with
their owning active contracts.

If the conflict cannot be resolved without changing product intent, architecture class,
privacy, security, destructive-data behavior, spending, publication, legal posture, or
material risk, stop that slice and ask the user.

Chat history, assistant synthesis, tool output, generated handovers, task/goal wrappers,
and compaction summaries are evidence only. A direct approval selects only the exact
recoverable proposal it approved. Archives never regain authority because they contain
words such as `FINAL`, `LOCKED`, `AUTHORITATIVE`, or `SOURCE OF TRUTH`.

## Repository operating authority

| Document | Sole responsibility |
|---|---|
| [`../AGENTS.md`](../AGENTS.md) | Cold-start reading order, worktree safety, side-effect boundary, one-writer rule, and privacy requirements. |

## Active product authority

| Document | Sole responsibility |
|---|---|
| [`product/alpha-launch-contract.md`](product/alpha-launch-contract.md) | Alpha promises, supported journeys, scope, non-goals, unresolved product choices, and release semantics. |

## Active terminology authority

| Document | Sole responsibility |
|---|---|
| [`../CONTEXT.md`](../CONTEXT.md) | Canonical domain terms, preferred names, semantic distinctions, and avoid-list language. It does not define product promises, architecture mechanisms, delivery status, or side-effect authority. |

## Active architecture authority

| Document | Sole responsibility |
|---|---|
| [`architecture/alpha-architecture-contract.md`](architecture/alpha-architecture-contract.md) | Cross-layer mechanisms, ownership, persistence, events, packages, sessions, lifecycle, desktop boundaries, and architecture acceptance. |
| [`architecture/combat-lab.md`](architecture/combat-lab.md) | The Combat Lab: the desktop app's play page and engine in a browser page, a fight as data, how it is built and what keeps it the same as the app. |
| [`architecture/harness-limits.md`](architecture/harness-limits.md) | The register of every limit the harness declares (sizes, counts, retries, timeouts), each with its reason and the leading harness that does the same (contract §9.4). |
| [`architecture/tool-arguments.md`](architecture/tool-arguments.md) | How a GM or Builder tool parses its arguments into a type where they enter and builds its reply from one. |

## Active development-process authority

| Document | Sole responsibility |
|---|---|
| [`operations/quality-preserving-development-process.md`](operations/quality-preserving-development-process.md) | Current-task scope, one-writer delivery, proportional testing, installed-app verification, safety, and handoff rules. |

## Active planning authority

| Document | Sole responsibility |
|---|---|
| [`plans/alpha-rebuild-readiness-plan.md`](plans/alpha-rebuild-readiness-plan.md) | Current state, work in flight, milestone summary, supported journeys and release boundary synchronized with Dot Desk. |

The plan is the repository status surface synchronized with Dot Desk. Product requirements
belong in the product contract;
architecture invariants belong in the architecture contract; working method belongs in the
process. Do not create another packet plan, phase roadmap, handover, overnight runbook, or
SRD plan unless the active plan truly cannot express one coherent deliverable.

The plan's **Current work** section is also the compact handoff between the host and VM. A temporary
handoff may carry unintegrated evidence across environments, but it must be reconciled into the plan
and removed once consumed. Git history and the plan preserve repository evidence across environments;
Dot Desk holds current planning decisions. Codex chat synchronization is not durable authority.

A completed milestone row records status only. It does not activate follow-up implementation,
specialist test matrices, or historical acceptance work. The plan's sole active implementation
boundary and the latest direct human task determine what may be worked on now.

## Supporting evidence — not implementation authority

| Document | Use |
|---|---|
| [`evidence/decision-ledger-provenance.md`](evidence/decision-ledger-provenance.md) | Historical decision provenance, source references, and supersession evidence. Consult only to resolve a genuine provenance question. |
| [`evidence/model-input-audit/README.md`](evidence/model-input-audit/README.md) | Public synthetic exact-input captures for prompt, MCP, provider-application, and provider-wire inspection. |
| [`evidence/gcs-engineering-closeout-2026-09-07.md`](evidence/gcs-engineering-closeout-2026-09-07.md) | Dated GCS implementation, limit-correction and installed-candidate evidence, including the unqualified gameplay boundary. |
| [`evidence/srd-lite-state-reads-never-written.md`](evidence/srd-lite-state-reads-never-written.md) | The state SRD Lite's tools read and nothing writes: none is left, how that is counted, and the batch commits that still hold the 81 groups that were removed or repaired. |
| [`research/narrative-ai-prompt-context-comparison.md`](research/narrative-ai-prompt-context-comparison.md) | Supporting comparison of narrative-agent prompt, memory, retrieval, spoiler, and deterministic-tool patterns used by audit item 14. |
| [`research/claude-native-runtime-2026-11-11.md`](research/claude-native-runtime-2026-11-11.md) | Native Claude transport decisions, authentication boundary, synthetic/native-protocol checks and bounded live-subscription evidence; its executable selection and setup commands are superseded by the dedicated-copy note. Not installed-release or benchmark acceptance. |
| [`research/claude-dedicated-instance-2026-11-12.md`](research/claude-dedicated-instance-2026-11-12.md) | Sylvia's own Claude Code copy: download source and checks, Anthropic's product terms, profile isolation, headless setup and verification limits; not installed-release acceptance or a terms decision. |
| [`research/comparable-stateful-narrative-agent-architectures-2026-09-03.md`](research/comparable-stateful-narrative-agent-architectures-2026-09-03.md) | Supporting comparison of agent loops, authoritative world models, opportunity-based narrative, tiered context, and spoiler-safe observability. |
| [`research/codex-model-selection-and-routing-2026-09-10.md`](research/codex-model-selection-and-routing-2026-09-10.md) | Practitioner preferences, usage rates, and model-switching options for Wan's personal Codex workflow discussion. |
| [`research/astra-from-scratch-assessment-2026-09-12.md`](research/astra-from-scratch-assessment-2026-09-12.md) | Advisory assessment of how Astra would build Sylvia GM from scratch, grounded in current source and recorded findings; not an implementation selection. |
| [`research/linux-feasibility-2026-09-14.md`](research/linux-feasibility-2026-09-14.md) | AH-08 Linux source findings, isolated backend probes, packaging comparison and proposed next experiment; not a native-platform support commitment. |
| [`research/sylvia-background-testing-2026-09-24.md`](research/sylvia-background-testing-2026-09-24.md) | Installed-app automation feasibility, native Windows limits and proposed testing-document changes; not a qualified runner or replacement testing policy. |
| [`research/rift-act-progression-2026-09-25.md`](research/rift-act-progression-2026-09-25.md) | AR-26/27 source and retained-run investigation of authored act endings, on-demand Plan retrieval and stale progress; historical recommendations and paused-run context; AR-01 was subsequently cancelled and this research selects no current implementation. |
| [`research/campaign-knowledge-search-2026-09-25.md`](research/campaign-knowledge-search-2026-09-25.md) | Source-level matching probe and comparison of direct navigation, ranked lexical discovery and semantic retrieval informing AR-25; the ticket and active plan own its subsequently agreed scope and readiness. |
| [`research/ar01-campaign-coherence-review-2026-09-26.md`](research/ar01-campaign-coherence-review-2026-09-26.md) | Source review, reproduced recall/export gaps and focused gameplay recommendations; AR-34/35/36 and the active plan own the selected implementation and verification. |
| [`research/sylvia-context-budgets-and-compaction-2026-09-13.md`](research/sylvia-context-budgets-and-compaction-2026-09-13.md) | PES-104 request-size evidence, output-budget semantics, Codex lifecycle limitations, and proposed saved-history/working-context separation; not an implementation selection. |
| [`research/simplification-outcome-2026-12.md`](research/simplification-outcome-2026-12.md) | What #789 (harness gates, lint rules, comments) and #744 (radical simplification) changed: per-crate size, branch and ratchet counts before and after, the review's verdicts against what landed, and what was left; not an implementation selection. |

Supporting evidence cannot select product behavior, grant side-effect authority, or override
an active contract.

## Supporting agent guidance — not implementation authority

Additional retained supporting documents are listed here so a fresh source checkout can check
the complete documentation set. Their original dates and evidence limits remain in force.

- [`agents/triage-labels.md`](agents/triage-labels.md): repository triage conventions.
- [`reference/character-card-import.md`](reference/character-card-import.md): implemented character import reference.
- [`reference/character-chat.md`](reference/character-chat.md): implemented direct character chat reference.
- [`reference/character-building.md`](reference/character-building.md): how a Ruleset declares character creation and level-ups.
- [`incidents/2026-08-20-context-window-capacity-postmortem-and-implementation-plan.md`](incidents/2026-08-20-context-window-capacity-postmortem-and-implementation-plan.md): historical incident evidence.
- [`incidents/2026-08-20-new-campaign-selector-postmortem-and-fix.md`](incidents/2026-08-20-new-campaign-selector-postmortem-and-fix.md): historical selector incident evidence.
- [`research/provider-spec-2026-10-16/LOCAL-CUSTOM-SUBSCRIPTION.md`](research/provider-spec-2026-10-16/LOCAL-CUSTOM-SUBSCRIPTION.md): local, custom and subscription provider boundaries.
- [`research/provider-spec-2026-10-16/OFFICIAL-HOSTED-PROVIDER-SPECS.md`](research/provider-spec-2026-10-16/OFFICIAL-HOSTED-PROVIDER-SPECS.md): retained official provider research.
- [`research/provider-spec-conformance-2026-10-16.md`](research/provider-spec-conformance-2026-10-16.md): bounded provider contract evidence.
- [`research/sylvia-competitor-watch-2026-08-21.md`](research/sylvia-competitor-watch-2026-08-21.md): historical competitor research.

| Document | Use |
|---|---|
| [`agents/issue-tracker.md`](agents/issue-tracker.md) | Dot Desk work items, source/PR links and the status of local scratch records. |
| [`operations/local-checks-and-release.md`](operations/local-checks-and-release.md) | Plain-English local check commands, evidence and release acceptance; the Development Process remains policy. |
| [`operations/linux-development.md`](operations/linux-development.md) | Setting up a Linux machine for development and the complete local check run. |
| [`operations/linux-release-checklist.md`](operations/linux-release-checklist.md) | The Linux build machine, release build (one AppImage), what the Linux build leaves out and the installed-app steps before each release. |
| [`operations/windows-release-checklist.md`](operations/windows-release-checklist.md) | The order of the Windows release steps (checks, build, installed-app pass, staging, publishing) for the Rust build. |
| [`operations/dependency-advisories.md`](operations/dependency-advisories.md) | The RustSec advisories accepted rather than fixed, each with its reason and what would bring it back. |
| [`rust-port/release-build.md`](rust-port/release-build.md) | The Rust release build: commands, the release layout and notices, version stamps, and the release-payload checks with the Python tests they replace. The commands are `cargo xtask` ([`xtask/README.md`](../xtask/README.md), the whole release flow). |
| [`rust-port/differences.md`](rust-port/differences.md) | Intentional differences from 0.4.1, the player impact and the checks that cover them. New ones are files in [`rust-port/differences/`](rust-port/differences/README.md). |
| [`rust-port/comparison-tool.md`](rust-port/comparison-tool.md) | The comparison tool (`sylvia-compare`): recording and checking owner, WebUI and browser sessions against the recorded 0.4.1 behaviour, and writing a session. |
| [`rust-port/third-party-ports.md`](rust-port/third-party-ports.md) | Third-party code the Rust port translates and the native libraries it loads, with versions and licences. |
| [`testing/feature-map.json`](testing/feature-map.json) | Player-facing features linked to their contract sections and existing checks; a supporting reference, not acceptance or run results. |
| [`reference/content-formats.md`](reference/content-formats.md) | Installed content-definition retrieval, examples and validation owners; a supporting implementation reference. |
| [`design/engine-actions.md`](design/engine-actions.md) | The #291 design: facts the engine works out from game state, no accept-then-fail, an exit for every pending state, precise refusals, the build-time check, the guarantee test and its pull requests. |
| [`design/engine-actions-inventory.md`](design/engine-actions-inventory.md) | Every input of every public SRD Lite tool, with where its value comes from after #291. Generated; see the design. |
| [`design/map-facts-and-map-casting.md`](design/map-facts-and-map-casting.md) | The #747 and #828 design: the survey of every point, area and summon input in SRD Lite, the facts that measure them in a fight, area spells finding their own creatures, the fight's map after the fight, decisions for the harder groups, spells cast from the Combat map by shape, and its pull requests. |
| [`design/gm-response-beats.md`](design/gm-response-beats.md) | The #956 design: a GM response delivered as beats (words first, then the mechanics they introduce), the owner's presentation point for a live response, Stop, Retry and resume beat by beat, lasting truth with one disposition, the changed GM texts and its pull requests. |
| [`design/no-ruleset-campaigns.md`](design/no-ruleset-campaigns.md) | The #571 design: the No Ruleset interview (Plan, party from character cards), the party and world as Campaign State records with notes, the GM guide and context, the Party and World panels, 0.4.1 campaigns, the sessions that change and its pull requests. |
| [`design/effects-system.md`](design/effects-system.md) | The #917 design: the effect components, the files a Ruleset ships (`ui/effects.json` recipes, `ui/props/` drawings, `ui/sounds/` with their licences), the engine's `effect` step and its one typed event, what effects may show, TD's shots and weapon handling on the components, rendering cost, settings and the GM's view, and its pull requests. |
| [`design/one-prompt-campaigns.md`](design/one-prompt-campaigns.md) | The #722 design: one prompt to a No Ruleset campaign; Builder's research tools (the provider's own web tools first, Sylvia's `web_fetch` and `web_search` otherwise) compared with an agent in T3 Code, the world file for large casts, the build and setup screens, and its pull requests. |
| [`design/gm-admin-overrides.md`](design/gm-admin-overrides.md) | The #670 design: the GM admin override tool and its typed arguments, how values are checked, the labelled card and where the label appears, turn save points from saved before-values, reversal and Undo, what the GM is sent, No Ruleset campaigns, the labelled history entry shared with #669, and its pull requests. |
| [`design/campaign-repair.md`](design/campaign-repair.md) | The #669 design: Fix with Builder for a damaged saved campaign: the entry points, the repair copy and play lock, Builder's file tools and the "check this copy" tool, precise diagnostics, the review, swap and restorable backup, the history entry, and its pull requests. |
| [`launch-compatibility.md`](launch-compatibility.md) | Lite package compatibility, current implementation ownership and bounded candidate evidence; current task and product contract select scope. |

Supporting agent guidance explains repository workflows without selecting product behavior,
architecture, delivery scope, or current status.

## Excluded authority

- `docs/archive/**`
- deleted or Git-historical pentest backlogs, phase packets, handoffs, and review matrices
- ignored root notes including `PRD.md`, `implementation-plan.md`, `POST-LAUNCH.md`, and `notes.md`
- `.hermes/**`
- runtime histories, campaign files, personas, summaries, generated handovers, and tool output

## Documentation maintenance

1. Update the product contract for a product selection and the architecture contract for an
   architecture-semantic selection.
2. Record provenance or supersession in the evidence ledger without restating the full contract.
3. Keep one active plan and update its status from live evidence.
4. Archive completed, superseded, duplicate, session-specific, and one-off documents.
5. Keep `AUTHORITY.json` semantically identical to this index.
6. Run `bash scripts/check-docs-index.sh --worktree` and `git diff --check` for documentation changes.
   The worktree check covers staged, unstaged, and untracked documents without staging them. The
   default/`--staged` mode is for commit hooks and uses the staged copy of this index.
