# Python test-suite audit: lane 1

Lane 1's share of the audit of Python's test suite against the Rust port (130 test files). The question for each file: does a Rust test, vector or comparison session reach every situation the Python tests reach? Where nothing did, the gap was closed with evidence generated from Python, and Rust was fixed wherever it answered differently.

## Method

- **Grouping.** Each file's tests are grouped by the situation they check, not test by test.
- **Classes.** Each group is classed as:
  - **covered** (`C`): a named Rust test, vector set or comparison session reaches it, and the evidence was read to confirm it;
  - **covered, composed** (`C (composed)`): each step is proven separately, but no single run chains them;
  - **not applicable** (`NA`): the reason is given; examples are build configuration and Python-only mechanisms;
  - **another lane's subject**: the group's subject belongs to a lane named by the manager;
  - **gap** (`GAP <id>`): nothing reached it.

  A "covered" claim without read evidence was treated as a gap.
- **How gaps were closed.**
  - Python's own code generated the vectors: the generators under `crates/*/tests/vectors/`, regenerated on Windows.
  - New comparison sessions were recorded from the Python owner.
  - Where a situation needs a real condition, such as a held file, a junction or a CRLF checkout, a direct Rust test reproduces it the way Python sees it.
  - Monkeypatched faults in the Python tests were replaced by real conditions both sides can reproduce: a file where a folder belongs, a Windows file held open without delete sharing, a junction.
- **Mismatches.** A mismatch was fixed in Rust to match Python. No difference was intended, so `differences.md` gains no rows.
- **Wording pins.** Frontend checks that Python hosted were ported to `tests/frontend_python_hosted.test.cjs`. Wording-only pins were not ported, except where they guard a product decision or a safety property (the manager's policy, 30 Nov).
- **Privacy.** Before each commit, every changed vector and fixture file was scanned for private content with the manager's term list, decompressed first (archives unpacked, `$repeat`, `$concat` and hex strings expanded). The only TD fixtures used are the public cleaned ones in `tests/fixtures/`.

## Totals

| Measure | Count |
| --- | --- |
| Groups covered | 265 |
| Groups not applicable | 10 |
| Groups whose subject is another lane's | 4 |
| Groups that were gaps | 60 |
| Gaps found | 34 |
| Gaps closed | 34 |
| Gaps partly closed (open parts named below) | 0 |
| Gaps handed to another lane | 0 |
| Gaps open | 0 |

## Rust behaviour fixed

- `workspace_files::os_error`: a file another program held open with no sharing read as `OSError [Errno 32]` on Windows. CPython maps a sharing or lock violation (Windows errors 32 and 33) to `EACCES`, so Python's `open` raises `PermissionError: [Errno 13] Permission denied`. Rust now answers the same (`audit_character_chat.rs`, real lock).

## Gaps

| Gap | Status | Python test | Evidence |
| --- | --- | --- | --- |
| A | closed | `test_builder_references` | Plan-completion launch at `participants` with saved references, its refusal without the Plan, its retry, and a parent re-answer that leaves the child's references unchanged: `generate_audit_interview_navigation_runs.py` / `tests/audit_interview_navigation.rs`. |
| B | closed | `test_builder_references` | Reference find paged at 50 with refusals (missing, traversal, empty and 121-character query, negative offset): `source_tool_vectors` `references` cases. |
| C | closed | `test_builder_archiving` | Archive refused while a Builder turn is held (`builder_chat_work_in_progress`), input to an archived chat refused ("not active"), restore: session `builder-archive-busy`. |
| D | closed | `test_builder_source_selection` | "different source snapshot" and "different Setting snapshot": `setting_snapshot_vectors` selection steps after a second candidate is installed. |
| E | closed | `test_builder_library`, `test_character_profiles` | No half-saved character listed; a failed profile publish leaves nothing: `audit_library_files.rs`, `character_profiles` unit test. |
| F | closed | `test_bundled_metadata_reuse` | A failed bundled admission is admitted again: `audit_library_files.rs`. |
| G | closed | `test_bundled_riichi` (preinstall) | Startup on a profile with an edited Riichi candidate, with or without its Setting, and a playing 0.1.0 campaign keeping its candidate: closed by lane 5's owner sessions `riichi-edited-with-setting`, `riichi-edited-without-setting` and `riichi-retained-010` (`crates/sylvia-compare/fixtures/riichi-preinstall/generate.py`), same on both platforms. |
| I | closed | `test_campaign_character_updates`, `test_campaign_inventory` | Campaign File save failures roll back (`campaign_file_save_failed`), made by a real SQLite trigger: `generate_audit_campaign_file_runs.py` / `tests/audit_campaign_file.rs`. |
| J | closed | `test_campaign_library_selection` | Guided start: exact repeat, resumed start, changed intent, premise or name refused ("basis differs"): session `guided-start-repeats`. |
| L | closed | `test_campaign_rules_update_knowledge`, `test_campaign_rules_update_bindings` | Knowledge collisions with the Plan and retained adventures, and additive knowledge adopted (`generate_audit_sequel_runs.py` / `tests/audit_campaign_sequels.rs`); an SRD Lite level-up earned after an adopted update and kept when the original rules are adopted back, and a compatible update's Plan consumers read the same before, from a backup and after a recovery, the adoption replaying (`generate_audit_rules_update_portable_runs.py` / `tests/audit_rules_update.rs`, Rust's own export, backup and recovery; databases compared row for row). |
| M | closed | `test_campaign_sequels` | Append refused while GM work runs; reads after an append; two concurrent appends admit one; overlapping story ids refused (`domain_records_vectors`); a two-adventure campaign exported, backed up and recovered with the same snapshot, adventures and endings, the append replaying (`generate_audit_sequel_portable_runs.py`, Rust's own export, backup and recovery). The next GM turn playing the new act through the real transport is lane 4's (provider transport). |
| N | closed | `test_character_card_import_lifecycle` | 80 completed imports, failed save and retry, a held pending preview (Windows), tamper retries, unknown and linked entries, linked preview folder, 256-profile limit, missing profile, legacy tamper: `card_vectors.json` `scripts`; 70 concurrent stages keep 64: `character_card_vectors.rs`. |
| O | closed | `test_character_chat` | Unsaveable text, long greetings, a scanner-locked file retried and a held one failing, reads beside saves: `character_chat_vectors` `unsaveable`, `audit_character_chat.rs`. One Rust fix (sharing violation read as `PermissionError`). Lone surrogates: not applicable, Rust strings cannot hold one and the protocol refuses it first. |
| P | closed | `test_character_rules` | Prepared rules rechecked with fresh table data, effectful programs refused, rule results projected, false conditions: `character_state_vectors` `contract` and `prepared` sets. |
| Q | closed | `test_character_first_run_references` | References over 16 MiB and 600 paths: `source_tool_vectors` large references case. |
| R | closed | `test_reusable_participants`, `test_character_profiles` | Genuine participant record formats 4, 3, 2 and 1, format 5 provenance hashed: `reusable_participant_vectors`. |
| T | closed | `test_alpha_f6c_canonical_frontend`, `test_gcs_message_presentation`, `test_sylvia_gm_identity` | 36 behaviour, safety and product-decision checks ported to `tests/frontend_python_hosted.test.cjs` (in `UI_JOURNEY`). The owner-side "no D&D terms" checks: session `ruleless-turn` compares the index and projection of a No Ruleset campaign. |
| U | closed | `test_gm_hotfix_upgrade` | Retirement by an initial literal false only, a saved pending queue, string choices and guidance as reviewed changes; the starter Cleric's save on each published Lite closure (Alpha4, Alpha5, the integration build, 0.3.23 to 0.3.26, 0.3.28) reviewed, adopted, replayed and refused in reverse, with its panels (`generate_audit_rules_update_runs.py` / `tests/audit_rules_update.rs`). The GM turn after the upgrade and the provider's tool aliases are lane 4's. |
| V | closed | `test_gm_reference_bounds` | An index past 2,048 files with an unreadable file: `knowledge_read` `crowded` base. |
| W | closed | `test_guided_campaign_draft` | A reviewed derived Plan saved as a reusable sibling without private content (`reusable_plan_vectors`), and through the owner's handler after a used customization subflow, the draft left unbound (`sylvia-owner/tests/audit_derived_plan_save.rs`). |
| X | closed | `test_inventory`, `test_campaign_inventory` | Projections with hidden owners, owned storage and visibility independent of knowledge (`domain_records_vectors`); inventory binding shapes (`manifest_vectors`). |
| Y | closed | `test_mechanical_inventory` | Ruleset-owned inventory reference (`knowledge_read` `mechanical` bases) and no fallback panel when the mechanic is unavailable (`audit_campaign_panels`). |
| Z | closed | `test_library_sources` | Ruleset adopted from a candidate with a foreign Setting; that candidate refused as the Setting source: `setting_snapshot_vectors`. |
| AA | closed | `test_owned_package_updates` | A shared world dependency kept once or refused when it differs; a new Setting owning updated rules; a Plan adopting an updated source with house edits: `setting_snapshot_vectors`, `plan_snapshot_draft_vectors`. |
| AB | closed | `test_panel_starting_layout` | Layout compiled (`ruleset_source_vectors`), admitted or refused (`package_materializer_vectors` `layout_*`), projected after reopen (`audit_campaign_panels` `layout`). |
| AC | closed | `test_plan_state_admission`, `test_ruleset_source_effects` | Required-state host features derived and enforced, non-boolean flags refused: `ruleset_source_vectors`, `package_materializer_vectors` `state_*`. |
| AD | closed | `test_ready_campaigns` | Covered: session `ready-campaigns` stops one start at its guidance warning (after creation, before the handoff) and resumes the same operation; final tables compared. |
| AE | closed | `test_required_character_completion` | The edited file's mistakes (`plan_snapshot_draft_vectors`, `reusable_participant_vectors` parses) and the completion publish from the launch context (session `required-completion-publish`). |
| AF | closed | `test_reusable_library_deletion` | A scanner-held file during deletion restores the entry for an exact retry: `audit_library_files.rs` (Windows, real lock). |
| AG | closed | `test_srd_starting_grants` | Second Wind bands, multiclass, Alert, schema bounds and duplicates: `character_state_vectors` `direct` and `schema` sets. |
| AH | closed | `test_weekend_candidate` | `tests/weekend_candidate_lite.cjs` runs against the Rust host, local and private HTTPS, in lane 5's browser sessions `weekend-candidate-local` and `weekend-candidate-private` (`crates/sylvia-compare/browser`, run by `check.sh`). It also passed in a separate run against `sylvia-gm --webui` on Windows, 30 Nov. |
| AJ | closed | `test_alpha_manual_campaign_plan` | CRLF text gives the same SRD archive, the byte-exact MIT grant is refused against its descriptor (`audit_library_files.rs`), and `package_payload` keeps non-text bytes (`bundled_packages` unit test). |
| AK | closed | `test_alpha_04_srd_source_authority` | The SRD Lite package record's identity, SRD 5.2.1 PDF hash and declarations path, with no legacy SRD path: `audit_bundled_content.rs`. |
| AL | closed | `test_bundled_catalog_reuse` | A second library read answers from the first read's validated packages with the copied bundled sources deleted in between; caller edits to nested choices leave later reads and the Rift authority unchanged: `audit_bundled_content.rs`. |

## Taken from lane 5

At the manager's request (30 Nov), lane 1 took two owner-driving browser tests from lane 5's list. They still run only against Python's in-process fixtures; they will run against the Rust host as browser sessions in `crates/sylvia-compare/browser`:

- **G-CJS-2**, `tests/frontend_campaign_rules_update.browser.cjs`: closed. It runs against the Rust host in the browser session `campaign-rules-update` (`crates/sylvia-compare/browser`), from a profile Python's own install path builds (`crates/sylvia-compare/fixtures/rules-update`), through public commands only: review, cancel, conflict and adopt, then the host relaunched (a new `relaunch` step for WebUI sessions) and the saved state, lock and re-selected workspace checked again.
- **G-CJS-3**, `tests/frontend_saved_choice_commit.test.cjs`: closed. Its projections are recorded from Python's owner and replayed by Rust (`audit_saved_choice.rs`): the saved choice, the commit and its retry, both narrations and a reopen, each projection and the final database equal to Python's, so the test's rendering checks hold on the Rust owner's projections.

## Taken from lane 3

Six tests of `tests/test_alpha_f3_package_publication.py` exercise lane 1's package admission and projection (lane 3 audited the file's store side):

| Test | Class | Evidence |
| --- | --- | --- |
| `test_player_facing_projection_excludes_private_campaign_plan_source` | covered (gap, closed) | `package_library_vectors` `projected`: a surface sourced from the private campaign Plan (`campaign_plan` with a path) projects nothing. |
| `test_f3_manifest_content_root_is_canonical_exact_and_archive_bytes_are_nonauthoritative` | covered (gap, closed) | `package_library_vectors` `publication`: a stored and a deflated, reordered archive of one package install with the same lock and closure. |
| `test_f3_manifest_rejects_duplicate_nonfinite_missing_extra_mismatched_and_aliased_content` | covered (gap, closed) | `publication`: duplicate and non-finite manifests, a missing and an extra member, a mismatched file hash and five aliased member names refused, nothing staged. |
| `test_f3_invalid_package_closures_fail_closed_without_fallback` | covered (gap, closed) | `publication`: a missing dependency, a self cycle, two primaries, a zero-capability primary and a doubled dependency refused. |
| `test_f3_closure_is_one_primary_typed_namespaced_exact_and_deterministically_ordered` | covered (gap, closed) | `publication`: four packages given out of order install as primary, left, shared, right, load orders 0 to 3, namespaced dependencies. |
| `test_f3_manifest_capabilities_govern_ordinary_synthetic_package_identity` | covered (gap, closed) | `publication`: a manifest-governed synthetic identity installs with its declared capabilities. |

## Taken from lane 2

| Test | Class | Evidence |
| --- | --- | --- |
| `tests/test_ruleset_expression_collections.py::test_creation_can_guard_an_optional_choice_before_indexing` (3 cases) | covered (gap, closed) | `character_state_vectors` `contract` set, `guarded index`: a creation calculation whose condition guards an optional choice before indexing it (bonuses 0, 0 and 7), through materialize, verify, rules, campaign initialization and placement. The file's other tests are lane 2's. |

## Files

### test_admitted_fixture_isolation.py (1 test)

| Group | Class | Evidence |
| --- | --- | --- |
| The test suite's admitted-library seed cache keeps campaigns isolated and revalidates changed bytes | NA | pytest fixture infrastructure (a cached admitted seed database for Python tests); Rust tests build their own stores per test |

### test_alpha_07_model_guidance.py (10 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Registry has ten stable neutral tiers; placement is exact empirical evidence; comparisons never hard-gate; unrated warns (`model_capability_unrated`); no rules is not applicable; decision identity binds model, requirement, evidence and override | C | `resolver_vectors`, `session_vectors` (`sylvia.capability.registry.v1`, placements, evidence SHA-256) |
| Warning, override and evidence survive handoff, reopen, export and recovery (`model_below_ruleset_minimum`); GM model switch keeps the handoff; legacy handoff reopens after a saved same-provider switch | C | `session_vectors`, guided `finalize_runs`, store `session_page_runs` / `campaign_index`, `recovery_runs` |
| Ruleset minimum required, valid and hash-bound; bundled Rulesets declare explicit minimums (t06, t02) | C | `manifest_vectors`, `bundled_vectors` |

### test_alpha_f6c_canonical_frontend.py (79 tests)

**Owner-side checks (other lanes; their subject is the owner, not the frontend):** create through the command bus, index projection, player projection talk/think/tool without private events, Inspector traces absent, THINK/TOOL cards collapsed by default, Stop through the authority command, manual retry through the bus, reconnect replays canonical and provisional events, no automatic retry, stopped session stays projected: 10 tests sent to lane 3 by name; create, execute and projection blocked without a verified handshake: 3 tests sent to lane 5 (30 Nov). 66 frontend tests stay here.

**Behaviour and safety checks (gap T, closed): none had a Node equivalent, so each was ported under its own name to `tests/frontend_python_hosted.test.cjs`; the two owner-side "no D&D terms" checks are covered by session `ruleless-turn` (a No Ruleset campaign's index and projection compared with Python's):**
- safety: `secret_patterns_absent_from_frontend_files`, `no_remote_content_loading`, `controls_do_not_depend_on_inline_handlers`, `provider_settings_are_owner_controlled_and_never_persisted_in_browser_storage`, `talk_markdown_preserves_structure_and_rejects_unsafe_markup`, `talk_markdown_renders_pipe_tables_and_keeps_cells_safe`, `skill_check_cards_handle_mismatch_missing_rolls_and_untrusted_text`, `ruleset_result_cards_use_the_safe_projected_operation_details`, `dm_tool_loop_is_grouped_into_one_spoiler_safe_activity_card`;
- product decisions: `no_dnd_ttrpg_assumptions_in_frontend`, `campaign_index_has_no_dnd_terminology`, `player_projection_text_has_no_dnd_terminology`, `js_no_client_side_truth_generation`, `js_no_automatic_retry`, `new_campaign_remains_available_without_a_configured_model`, the model-guidance notices removed (#258 pins inside `test_guided_draft_controls...`);
- behaviour: `talk_markdown_does_not_treat_pipe_prose_or_fenced_tables_as_tables`, `talk_markdown_normalizes_common_latex_arrows`, `campaign_index_failure_is_not_rendered_as_an_empty_library`, `turn_lifecycle_keeps_send_locked_until_terminal_or_recovery`, `campaign_confirmation_and_handoff_are_single_flight`, `streaming_polls_authoritative_projection_only_while_pending`, `periodic_index_refresh_does_not_starve_stream_heartbeats`, `periodic_navigation_refreshes_never_overlap`, `panel_actions_use_a_fresh_authoritative_revision`, `projection_polling_preserves_stable_chronology_dom_and_scroll`, `skill_check_cards_render_player_safe_results_and_calculations`, `skill_check_cards_do_not_infer_rejected_or_missing_results`, `blank_opening_and_opening_retry_use_specific_recoverable_states`, `committed_handoff_reports_an_opening_interruption_not_start_failure`, `preflight_rejection_keeps_the_ready_interview_visible`, `navigation_restores_guided_interview_before_chronology_clear`, `guided_campaign_resume_selects_the_highest_construction_revision`, `session_submission_maps_internal_fields_to_tauri_arguments`, `durable_mechanics_choice_is_owner_projected_and_explicitly_resolved`.

**Text pins (NA: frontend wording and markup; the Node suite and screenshots cover behaviour):** sidebar brand and Builder labels, home heading, existing character without a rename field, no manual customization button, talk typography, despilled portrait, central chronology, panel host, dedicated settings, session themes, command routing names, purge frame, construction controls, form suggestions off, developer diagnostics, guided Rift bridge, compatibility bindings, no Rift shortcut, package picker wiring, ruleset browser, source picker, output limit, model selector, admin audit, left sidebar, home shelves, tutorial sprites, guided draft controls (except the #258 removal pins), session chrome, renderer thread, removed widgets styles.

### test_alpha_f6g_builder_package_journey.py (14 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Normalized package materializer is one deterministic admitted seam; resolves a local draft dependency; Builder materializer deterministic, bounded (descriptor reads, tree before sorting), workspace-private, fails closed before publication, reports a missing engine capability without publishing | C | `package_materializer_vectors` (bounds, refusals, links, case-folding names), `ruleset_source_vectors` (required features) |
| Ruleset publication tool only in the canonical Builder session; owner callback returns the same candidate on replay; owner dispatch composes the tool and refuses an invalid runtime without a candidate | C | `builder_turn_vectors` (tool offer per mode), `builder_publication` vectors, sessions `builder-ruleset-publish`, `builder-chat-turn` |
| Campaign confirmation refuses an unknown Builder skill atomically | C | session `campaign-construction` (skill refusal) |
| Published candidate and tool evidence survive later stream cancellation | C | `builder_runner_vectors` (cancellation after tool results) |
| Ordinary Builder publishes a candidate, then the neutral runtime plays and reopens | C (composed) | `builder-ruleset-publish` (publish), session `ruleless-turn` and lane 2's runtime vectors (neutral play) |

### test_alpha_manual_campaign_plan.py (23 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Plan skill explains the required Player Character | C | `builder_foundation_vectors` `skills` (skill texts by SHA-256) |
| Bundled package text identity independent of checkout line endings (CRLF to LF for text suffixes, binaries kept) | Gap AJ (closed) | Found: Rust converts (`bundled_packages.rs:213`, `bundled_campaign_plans.rs:311`) but every vector reads LF files; no test feeds CRLF. Closed by: see gap AJ above. |
| Genuine Rift Plan binds Ruleset and Severed Lands; bundled catalog loads Rift with current bindings | C | `plan_snapshot_vectors`, `plan_catalogue_vectors`, `content_catalog_vectors` |
| Creation catalog groups raw candidates into logical choices, enumerates once and refreshes, keeps the current bundle over a stale equal version, prefers the latest successful same version and higher versions | C | `creation_catalog_vectors` |
| Builder discovers the bundled hierarchy and prepares setup; finds a Ruleset without its exact title; nested owned content as independent JSON; content tools refresh after a same-turn publication; generic Plan without an adapter setup id | C | `catalog_tool_vectors`, `source_tool_vectors` (`setup_ready`), session `builder-chat-turn` |
| Setting knowledge refuses ambiguous or missing sources; Plan refuses a wrong binding, missing reference and private path; opening direction optional private guidance; materializer refuses duplicate keys | C | `manifest_vectors`, `campaign_plan_vectors` (`opening_direction`), `campaign_plan_materializer_vectors` |
| General Builder inspects and publishes a Plan; Plan tools follow the selected package authority; draft tool materializes and publishes a closed Plan and accepts paths from source inspection; owner projects Plan tools from the current lock; neutral closure exposes its own Plan sources | C | `plan_tool_vectors`, `listing_vectors` / `turn_setup_vectors` (Plan tools from the lock), `builder_reference_vectors` |

### test_builder_archiving.py (5 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Builder chat archive/restore round trip: stopped, restore keeps name and context, idempotent, Interview chat refused, unknown refused | C | session `library-commands` steps 59-69 (archive twice, restore twice, `${srd_builder}` and missing refused, index after each); data folder compared |
| Archived chat admits no session work ("not active") | Gap C (closed) | Found: no session submits to an archived Builder chat. Closed by: see gap C above. |
| Archive refused while Builder tools run or the provider loop has admitted work (`builder_chat_work_in_progress`) | Gap C (closed) | Found: no session archives during a held Builder turn. Closed by: see gap C above. |
| Campaign archive refused during active work; idle open turn kept across archive, restart and restore, session context unchanged | C | `sylvia-app/tests/lifecycle.rs` (generate_lifecycle_runs.py: played DM campaign with Builder+DM sessions, `busy` campaign work, archive/restore transitions with session handling, database compared) |
| Archive after Builder-to-GM handoff stops the Interview and GM; restore keeps both histories | C | same lifecycle runs (the played profile is a handed-off campaign; DB compared after archive and restore) |

### test_builder_character_examples.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| `with_character_examples`: 12 SRD Lite examples for a player character, none for a companion, input references unchanged; no Ruleset gives none; another Ruleset gives none | C | `reference_reader_vectors` `examples` group (both purposes, changed references) |
| Examples are readable owned snapshots (SHA-256 matches); reopen reads them | C | `reference_reader_vectors` `reader` group (references with character examples) |
| Provider history names example paths, never their authored text | C | `builder_foundation_vectors` launch cases with `character_examples` |
| Each example passes the participant draft check unpublished | C (checker on the real SRD declaration: `character_tool_vectors`); all 12 starters' validity: see test_bundled_starter_characters |  |
| Child launch carries the examples; parent unchanged; no participant files written | Gap A (closed) | Found: . Closed by: see gap A above. |
| Copying an example to the workspace and editing it leaves the snapshot unchanged | C | `source_tool_vectors` `reference_copy` |

### test_builder_character_profiles.py (2 tests; one parametrized over profile v1/v2)

Owner-transport journeys; covered by composition, each piece proven separately:

| Group | Class | Evidence |
| --- | --- | --- |
| Unbound Builder saves a profile (v1, v2): content definition, write, check valid, publish (`campaign_ready` false), discovery finds it, catalog lists it as `character_profile` after reopen | C | `character_tool_vectors` (`character_profile_tools`, `content_definition_tool`: check/publish answers and callbacks); `character_profile_vectors` (save/load, v1 and v2); `creation_catalog_vectors` / `catalog_tool_vectors` (discovery and catalog rows); Builder turn wiring with scripted tool calls: session `builder-chat-turn` |
| Pinned adaptation: launch with a profile replays exactly, stale SHA refused (`stale_character_profile`), invalid profile refused (`character_profile_invalid`); copy reference, incomplete draft refused, check, save keeps `source_profile`; companions list the save not the source; offline replay after reopen; sibling and corrected saves keep the source | C | session `creation-subflows` (profile checks, launch replay); `character_profile_vectors` (`stale_character_profile`); `character_tool_vectors` (`character_profile_invalid`, participant check/publish with `source_profile`); `participant_catalog_vectors` (companion options); `builder_foundation_vectors` (launch text excludes reference text) |

### test_builder_character_reuse.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Saving a character whose state location is missing reports `campaign_ready` false with the "state location" reason, in the save and the catalog | C | `character_tool_vectors` (publish answers), `participant_catalog_vectors` / `creation_catalog_vectors` ("state location" reason) |
| Explicit reuse copies an unchanged character into a revised Setting, keeps the source untouched | C | `character_tool_vectors` (`reuse_character_copy_tool`), `reusable_participant_vectors` (copy to new Setting version) |
| Plan Builder checks a required character without saving (`check_participant_draft` offered, publish not; `complete_entity_state`) | C | `character_tool_vectors` (participant draft check, `complete_entity_state`), `builder_turn_vectors` (tool offer per purpose) |
| Open, repair and save a character: stale, path escape, overwrite refused (`stale_character`, `character_draft_path_denied`, `stale_file`); saved copy keeps authored profile and source | C | `character_tool_vectors` (`character_draft_tool`: `stale_character`, `character_draft_path_denied`; write `stale_file`), `reusable_participant_vectors` |

### test_builder_library.py (9 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Independent non-D&D character save: tool exposes the Setting's schema (closed object, entity_state as text), rejection lists validation issues without private text, saved kind/Setting/Ruleset, parent revision unchanged, saved file reloads, chat has no campaign | C | `character_tool_vectors` (tool definitions from declarations, rejections, publish callbacks), `reusable_participant_vectors` (save/load), Builder turn wiring: session `builder-chat-turn` |
| First-reply title ("My relay companion", "Vela · Character"); title preference never sent to the model | C | `builder_foundation_vectors` (title, `builder_title_preference`), store `session_runs` |
| Several character schemas need an explicit valid `schema_id` | C | `character_tool_vectors` cases with two declarations (`schema_id` missing, unknown, each valid) |
| entity_state JSON text keeps its types on reload; invalid entity_state refused (`participant_artifact_invalid`, message <= 500) without publishing | C | `character_tool_vectors` |
| SRD type errors are correctable without partial publication | C | `character_tool_vectors` on the real SRD declaration |
| A library refresh never sees a half-saved character | Gap E (closed) | Found: Rust saves through a staged folder then `rename` (`reusable_participants.rs:625-628`), but no test lists the library while a staged folder exists. Closed by: see gap E above. |
| Independent Plan save is catalogued and selectable later as a Builder reference | C | `plan_tool_vectors` (publish), `creation_catalog_vectors`, `builder_reference_vectors` (saved Plan sibling as a reference) |
| Explicit title renamed while stopped stays protected; Ruleset publication refines an automatic title but keeps a manual rename | C | store `session_runs` (automatic/manual renames, stopped chats); `builder-ruleset-publish` recording (refined "· Ruleset" title) |

### test_builder_references.py (6 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Explicit Builder choices and an Interview launch capture the same snapshot (candidate, Plan SHA, ruleset package) | C | `sylvia-app/tests/builder_reference_vectors.rs`: `capture_content_references` over choices incl. (`srd`, Setting, -, `a-debt-in-iron`) and `capture_launch_references` over the `srd_plan` Interview state, both on real archives; both outputs equal Python's, so they agree as Python's do |
| Unavailable Ruleset, Setting or Plan is refused with its message | C | same vectors: choices `unknown`, (`srd`, `pneuma.other`), (`srd`, Setting, -, `missing-plan`); outcome records class and message |
| Plan launch at `participants` without the Plan reference is refused | C | `interview_navigation` scenario `characters` |
| Plan launch at `participants` WITH saved references: independent chat, no campaign, opens at `participants`, references persisted, reopen keeps them | Gap A (closed) | Found: `interview_navigation.rs` always passes `references: None`; no session launches a plan subflow at `participants`. Closed by: see gap A above. |
| Reference reader reads the saved Plan JSON/Markdown and package files | C | `reference_reader_vectors` `reader` group: paths and each read's SHA-256 over captured references (Plan, examples, profile) |
| Reference copy tool copies Plan files into the workspace | C | `sylvia-agent/tests/source_tool_vectors.rs` `reference_copy` cases (files written compared) |
| Sources stay exact after reselection and restart (child unaffected by parent re-answer) | Gap A (closed) | Found: . Closed by: see gap A above. |
| Find is literal, paged at 50, excerpt-bounded, scoped; invalid path/empty/121-char query/negative offset refused without reading | Gap B (closed) | Found: source_tool_vectors `find` cases have 2 matches only, no 50-cap paging, no find refusals for traversal/121 chars/offset -1. Closed by: see gap B above. |
| Non-D&D installed Ruleset: references capture and read its runtime and Setting; read_many equals single reads; no Plan path | C | builder_reference_vectors (Riichi candidate `cand-riichi`), reference_reader_vectors (installed candidate `cand-cart`, `no_plan`), source_tool_vectors `read_many` |

### test_builder_session_migration.py (7 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Fresh database: discovery finds nothing and creates no session tables | C | `sylvia-owner/tests/legacy_builder_launch.rs` |
| Old content chats migrate: history, sources (candidate references), detached files, Interview state cleared, prompt without `complete_creation_subflow`; later campaign edits, trash and purge leave the chat | C | `builder_migration_vectors`, `legacy_builder_store.rs` (`detach` cases: real migration, repeat, refusals; tables and storage tree compared) |
| Name-only old reference kept without claiming an exact version ("no recoverable exact source versions") | C | `builder_migration_vectors` |
| Interrupted workspace copy is retried before detachment; existing unrelated target and path escape refused | C | `legacy_builder_store.rs` `workspace` cases (copy, absent source, retry, existing targets, identities that are not directory names) |
| Owner startup migrates and the chat continues with its saved workspace | C | `legacy_builder_launch.rs` |
| Campaign customization keeps its link and completion prompt | C | `builder_migration_vectors` (purpose not content refused), `builder_turn_vectors` (`complete_creation_subflow` prompt) |

### test_builder_source_selection.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Plain Builder selects a discovered bundle (alias), Setting, reads, checks, publishes in one turn, reopens with the same references | C | `setting_snapshot_vectors` `selection` (unadvertised, alias, select, again, select_setting), `source_tool_vectors` (`builder_ruleset_selection_required`), session `builder-chat-turn` (select Ruleset and Setting, check, publish in one turn) |
| Unadvertised Setting refused ("exact Setting"); contextual Builder keeps its original selection | C | `setting_snapshot_vectors` (`select setting first unadvertised`, `repair chat select`) |
| Reselecting a different source or Setting snapshot refused ("different source snapshot", "different Setting snapshot") | Gap D (closed) | Found: Rust has the refusals (`builder_source_selection.rs:116,180,201`) but `select other ruleset` fails earlier ("references are unavailable"); no vector reaches them. Closed by: see gap D above. |

### test_bundled_campaign_collection.py (5 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Flagship references Setting secrets by `setting_fact_id`; inline collisions refused ("use setting_fact_id") | C | `campaign_plan_vectors` |
| Collection is public and complete (17 Plans, summary, browsing format), no library copies, base and flagship Setting hashes | C | `plan_catalogue_vectors` (repository collection), `content_catalog_vectors` (bundled content catalog with starting party) |
| Interview and Builder use each built-in's exact retained content (closure, Plan id, world SHA, Tavin Bell campaign-ready) | C | `selection_vectors` (resolution logic on Last Cart Through, A Debt in Iron, Rift) with every Plan's snapshot validated in `plan_catalogue_vectors`; `builder_reference_vectors` (bundled Plan rows) |
| Build inventory: only selected Plans' files, fixed character included, 18 plan.json, invalid identity refused | C | `plan_catalogue_vectors.rs` runs `bundled_plan_files` on the repository root and synthetic collections |
| A fixed built-in exports without setup and coexists with its imported copy (18 Plans, archetype campaign-ready) | C | session `plan-export` (three built-in Plans exported, compared by SHA-256), `plan_bundle_runs` (Plan installed as a new artifact), `creation_catalog_vectors` |

### test_bundled_exact_reuse.py (1 test)

| Group | Class | Evidence |
| --- | --- | --- |
| `_archive(drafts)` reuses an identical archive and rebuilds for a changed record or payload; cache bounded to 4 | NA | Python's internal cache keyed by caller-supplied drafts. Rust has no caller-drafts entry point: `BundledPackages` materializes its own sources once (`OnceLock`); the archive bytes themselves are proven by `bundled_vectors` |

### test_bundled_licence_notices.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Bundled content keeps source notices (SRD 5.1, 5.2.1, CC BY 4.0, publisher Pneuma IO) through materialization and admission; PolyForm text and additional permissions delivered, draft excluded | C | `bundled_vectors` (every bundled archive byte for byte, so every notice file) |
| Licence resources listed in the Tauri bundle config | NA | release packaging configuration, not owner behaviour (the files and config are unchanged by the port) |

### test_bundled_metadata_reuse.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Cold consumers share one admission and keep exact source keys | NA (memoization; outputs proven by `bundled_vectors`) | Rust shares one `BundledPackages` per process |
| A failed bundled admission is never reused (raised again next call) | Gap F (closed) | Found: Rust sets the `OnceLock` only on success (`bundled_packages.rs`), but no test shows a failure followed by a retry. Closed by: see gap F above. |

### test_bundled_riichi.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Shipped Riichi archive is the validated tile-presentation package (hash, manifests, format 4) | C | `bundled_vectors` |
| Fresh owner offers SRD and Riichi; reopen installs nothing more | C | `sylvia-owner/tests/preinstall.rs`; first-launch databases compared byte for byte in every session |
| Startup keeps an edited Riichi candidate and a user's draft, supplies a missing Setting; a playing 0.1.0 campaign keeps its candidate | C (gap G closed by lane 5) | sessions `riichi-edited-with-setting`, `riichi-edited-without-setting`, `riichi-retained-010` (`fixtures/riichi-preinstall/generate.py`) |

### test_bundled_srd_identity.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Checked-in Lite record is canonical and describes every payload byte; regeneration idempotent; admission keeps its root | C | `bundled_vectors` (archives, locks, content roots) |
| Bundle export refuses stale source claims; archive admission refuses one corrupted claim ("Package archive admission failed") | C | `archive_vectors` / `archive_handler_vectors` (corrupted claims), `bundled_vectors` (synthetic drafts) |

### test_bundled_starter_characters.py (5 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Twelve starters publish, calculate and materialize; catalog rows (`builtin_starter`, `starter_preview`), resources per class, sources kept; saved copy is independent; reopen | C | `starter_vectors`, `character_state_vectors` (twelve starters), `participant_catalog_vectors`, `reusable_participant_vectors` |
| Every bundled Plan's policies and exact Setting snapshots; wrong selections refused | C | `selection_vectors`, `rift_vectors` (`player_archetypes`) |
| Starters elsewhere need an explicit compatible copy or adaptation (`character_adaptation_required`) | C | `character_tool_vectors`, `reference_reader_vectors` `copy` group |
| All twelve start, save and reopen through the owner | C | `party_vectors` (`materialize_library_party` with starters), `character_state_vectors` (each of the twelve starters' state), `construction_handoff` vectors (finalize); no session uses a starter by id, so the owner-protocol run itself is composed, not replayed |

### test_campaign_catalog_invalid_entries.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| One invalid saved Plan or character is isolated as one unavailable row ("Saved Campaign Plan unavailable", "Saved character unavailable"), no private value, healthy choices kept | C | `creation_catalog_vectors` |

### test_campaign_character_updates.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| No Ruleset people and objects stay durable campaign state through `update_campaign_file` | C | `campaign_file_vectors` / `campaign_file_runs` (No Ruleset updates, reference reads) |
| Shared character update changes canonical carried inventory; specialised inventory panel; refusals (`active Ruleset inventory`, `character_fields_require_bookkeeping`, mechanics rejections) leave the snapshot unchanged; replay and idempotency conflict; purchase; reference reads; reopen | C | `campaign_file_srd_runs` (SRD character updates and refusals), `campaign_panel_runs` (dnd-inventory instead of generic) |
| A failed save rolls back (`campaign_file_save_failed`) | Gap I (closed) | Found: Rust raises it (`authority/campaign_file.rs:116,151`) but no run injects a save failure. Closed by: see gap I above. |

### test_campaign_chooser_previews.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Chooser shows 17 built-ins with public opening previews (pitch, length, no later plot) | C | `plan_catalogue_vectors` (repository collection rows) |
| Retained exact story copy uses the safe hook; an edited payload or Markdown gets none | C | `plan_catalogue_vectors` (`known_builtin_public_summary`) |

### test_campaign_endings.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Ending format and the ongoing final-act exception keep finite-act rules; only one completion | C | `campaign_plan_vectors`, `plan_reading_vectors` ("Only one") |
| Saved ending choice: earned (required acts), private-safe, anchored after the narration, refusals ("does not support", "already saved"), saved as OOC, survives reopen | C | `ending_choice_runs` (every refusal and saved choice), store `session_page_runs` (`campaign_ending_choice` in pages) |

### test_campaign_inventory.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| A specialised inventory panel replaces the generic one without a new binding | C | `campaign_panel_runs` (`generic_inventory`), session `campaign-panels` |
| Public inventory uses visibility, not character knowledge; no write on read | Gap X (closed) | Found: `campaign_panel_runs` has `generic_inventory` panels but none with projected holdings (owner, holder, carried, owned). Closed by: see gap X above. |
| Fallback inventory: establish, borrow, quantities, refusals atomic, replay, idempotency conflict, reopen | C | `campaign_file_runs` (Waystation holdings, borrow, refusals) |
| Fallback inventory save failure (`campaign_file_save_failed`) | Gap I (closed) | Found: as above. Closed by: see gap I above. |

### test_campaign_knowledge_search.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Natural queries find exact sources without bodies; unrelated queries empty; current campaign names precede the reusable baseline ("Campaign State remains current truth") | C | `knowledge_search_vectors`, `rift_runs` (stern-north/stern-south ranking) |

### test_campaign_library_selection.py (5 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Library party handoff uses declared state and keeps profiles (options, required row without private fields, world resources, spatial scene, map tokens, Plan payload, outline bound) | C | `selection_vectors`, `party_vectors`, `rift_runs` (`structured_outline`), guided `finalize_runs` |
| Guided start: stale selection refused (`campaign_library_selection_invalid`) with nothing written; exact repeat; resumed start; changed intent refused ("basis differs") | Gap J (closed) | Found: `selection_vectors` covers the selection refusal; the owner handler's repeat/resume/changed-intent logic (`sylvia-owner/src/commands/campaigns.rs:1138-1150`) is never run: sessions start each campaign once. Closed by: see gap J above. |
| Plan world refuses duplicate, foreign, reserved and conflicting state ("conflicting identities", "must be an object") | C | `rift_vectors` |
| Party selection rechecks roles, limits and unavailable sources ("state location", "required Setting character", "starting party policy"); fixed identity; incomplete packaged character unavailable | C | `party_vectors`, `selection_vectors` |

### test_campaign_plan_act_completion.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Admission refuses acts without resolvable required objectives; act reads include required endings without future preparation; old admitted act with a missing objective fails clearly ("completion references are unavailable"); saved act reference keeps conditions, private visibility, bound, reopen | C | `campaign_plan_vectors`, `plan_reading_vectors`, `content_read_runs` (`read_campaign_reference`) |

### test_campaign_plan_skill_examples.py (5 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Builder retrieves a complete valid worked example from its skill references (text equals the Plan files) and the importer admits it with its bindings | C | `builder_foundation_vectors` `skills` (each reference's text SHA-256), `plan_snapshot_vectors` / `plan_catalogue_vectors` (the worked-example Plans validate against their snapshots) |
| Stale binding or missing source reference refused | C | `plan_snapshot_vectors` |
| Reference lookup outside the advertised catalog, or of another skill, refused (`skill_reference_unavailable`) | C | `builder_foundation_vectors` (unknown reference per skill) |
| Fixed protagonist ready after import into an empty library | C | `plan_bundle_runs` (Plan install on an empty owner), `selection_vectors` (fixed Player Character `campaign_ready`) |

### test_campaign_rules_update.py (13 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Preview, cancel, adopt, replay and reopen keep state, sources and the other campaign; panel added | C | `rules_update_runs` scenario `prepared` (options, previews, adoption, replay, conflicting replay, DB compared), session `rules-update` |
| Conflicts explained and not applicable (removed panel, changed panel source, tool input, prompt content, renamed panel, removed runtime record) | C | scenario `conflicts`, `reviewed` (`added_panel_data` reviewed) |
| Stale, tampered and cross-campaign previews refused | C | scenario `prepared` (tampered, cross-campaign, stale after rename) |
| Later open TURN and active work block preview and adoption ("Stop Session", "completed TURN", "active work") | C | scenario `prepared` |
| Failure rolls back; retry reuses the activation receipt | C | scenario `prepared` (failure before commit), `setting` (fault before) |
| Recovery preview never restores old progress; return to a retained version keeps play | C | scenarios `prepared` (recovery refused), `retained` |
| Actual Lite additive update keeps saved mechanics | C | `srd_runs.json`, `rift_runs.json` |
| New state validation refuses unsafe saved values ("Saved field") | C | scenario `unsafe` |
| Owned Setting snapshot keeps characters, source and other campaigns | C | scenario `setting` |
| Panel source changes other than added fields stay a conflict; added source fields are reviewed | C | scenarios `conflicts`, `reviewed` |

### test_campaign_rules_update_bindings.py (7 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Accepted Plan reads survive adoption, play, recovery and reopen; structured removals are conflicts | C | `rules_update_runs` scenario `plan` (each removal previewed and refused, the update adopted and replayed), `content_read_runs` |
| Lite level-up after an update keeps earned progress on recovery | Gap L (closed) | Found: `srd_runs.json` adopts on SRD Lite but plays nothing after it; no recovery preview after progress. Closed by: see gap L above. |
| Generic activation or another campaign's history confers no compatible authority ("binding is stale"); marker-only legacy receipt never does | C | `content_read_runs` ("Campaign Setting knowledge binding is stale", 12 reads) |
| Generic activation cannot spoof the compatible-update marker ("reserved") | C | `activation_runs` (`reserved_migration_identity`) |
| Owner-stamped compatible authority survives backup, export and recovery | Gap L (closed) | Found: the export, recovery and backup vectors compare rows byte for byte, but none uses a profile with a compatible update adopted. Closed by: see gap L above. |

### test_campaign_rules_update_knowledge.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Candidate knowledge colliding with the accepted Plan or a retained adventure is a conflict ("Accepted Plan or retained adventure knowledge conflicts"), nothing changes | Gap L (closed) | Found: Rust has it (`campaign_rules_update.rs:1105`) but no run records it. Closed by: see gap L above. |
| Safe additive knowledge composes with retained adventures and reopens | Gap L (closed) | Found: no run adopts a knowledge update on a campaign with a retained adventure. Closed by: see gap L above. |

### test_campaign_sequels.py (16 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Append keeps original state, history and sources, maps ids, adds the new order; preview has no effect; replay after reopen | C | `campaign_sequel_runs` scenario `append`, session `campaign-sequels` |
| Stale narration refused without a state revision | C | scenario `stale` |
| Failure rolls back evidence, Plan and revision; retry; idempotency conflict | C | scenario `rollback` |
| Incompatible or unreviewed additions change nothing; repeated private fact; missing contained source after review; interrupted reply must be resolved; other campaign and library bytes unchanged | C | scenario `append` (Repeated Fact, Missing Closure, campaign-other, review checks), `interrupted` |
| Source adventure ids mapped without changing world or prose | C | scenario `append` (preview mapping) |
| Two concurrent requests admit one adventure | Gap M (closed) | Found: no concurrent append. Closed by: see gap M above. |
| Active GM work blocks append ("work is running") | Gap M (closed) | Found: . Closed by: see gap M above. |
| Export, recovery and backup keep both adventures | Gap M (closed) | Found: . Closed by: see gap M above. |
| Unresolved preparation usable next adventure; early old ending does not gate unplayed acts | Gap M (closed) | Found: no read after append in the runs. Closed by: see gap M above. |
| Overlapping act/objective ids need author repair ("identities overlap") | Gap M (closed) | Found: not recorded. Closed by: see gap M above. |
| App transport: the next GM turn sees the continuation instructions and plays the new act | Gap M (closed) | Found: `campaign-sequels` stops at the append. Closed by: see gap M above. |

### test_canonical_json.py (6 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Canonical bytes are exact for nested values and match the previous capture | C | `sylvia-domain` `package_library_vectors` and `sylvia-base` `pyjson_vectors` (canonical encoding byte for byte) |
| Nested non-JSON values refused; containers captured before serialization; scalar subclasses and int/str key collisions ("last key wins") | NA | Python's object model: mutable containers, subclasses of `int`/`str`, non-string keys. Rust's `Json` is immutable with string keys only, so none of these values can exist |

### test_character_card_import_lifecycle.py (18 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Stage, confirm, load original; tampered preview or import refused; digest bound to captured bytes; missing or invalid confirmation creates nothing; completed preview retired after a verified save; builder-saved original cannot bypass the desktop preview; 64 pending previews block new sources | C | `character_card/card_vectors.json` `lifecycle` (steps with every file afterwards) |
| Collisions keep data and root fields with a truthful report; inert collisions execute nothing | C | `card_vectors.json` `previews` (root fields and collisions) |
| More than 64 completed imports keep originals, profiles and retries (80 profiles) | Gap N (closed) | Found: lifecycle stages 64 pending only. Closed by: see gap N above. |
| Failed profile save keeps pending and original for retry; retirement failure retries without duplicates; retry revalidates saved bytes and never rewrites tamper; legacy tamper left intact | Gap N (closed) | Found: no fault steps. Closed by: see gap N above. |
| Unknown and unsafe pending entries never retired; preview-root reparse guard blocks traversal | Gap N (closed) | Found: . Closed by: see gap N above. |
| Concurrent stages keep the 64 bound | Gap N (closed) | Found: . Closed by: see gap N above. |
| Existing 256-entry profile library limit kept; a missing saved profile cannot recreate a retired confirmation | Gap N (closed) | Found: . Closed by: see gap N above. |
| Builder collision preview/import needs the exact version (`stale_file`) | C | `character_tool_vectors` (card tool `stale_file`) |

### test_character_chat.py (18 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Persona prompt from card data with placeholders filled, never prior-rule text; greeting; idempotent create; catalog; stale profile | C | `character_chat_vectors` (`pure` persona cases, scripts), session `character-chat` |
| Send saves both messages, reopens, retries safely; stale chat; failed or empty reply saves nothing; one reply at a time (`character_chat_busy`) | C | `character_chat_vectors`, `character-chat` recording (held reply busy) |
| Removed card leaves a readable read-only chat (`character_card_unavailable`); re-imported identical card continues it | C | `character_chat_vectors` |
| History keeps recent messages within budget; damaged chat files counted (`unreadable_count`) | C | `character_chat_vectors` |
| Streamed reply joined without reasoning, no tools | C | `character-chat` recording (model request without tools) |
| Owner protocol: no model (`character_chat_model_unavailable`), converse, restart, reopen, list | C | session `character-chat` |
| Chat too large to read back never written (`character_chat_limit`); invalid message refused | C | `character_chat_vectors` |
| Unsaveable text cleaned; long greeting that grows with the name; nothing unreadable written (`character_chat_unsaveable`) | Gap O (closed) | Found: Rust has `character_chat_unsaveable` (`character_chat.rs:404`), not recorded. Closed by: see gap O above. |
| Briefly locked file retried, failed save leaves the last chat | Gap O (closed) | Found: Rust retries on `PermissionDenied` (`character_chat.rs:424`), no test. Closed by: see gap O above. |
| Reopen reads while a reply is saved | Gap O (closed) | Found: no concurrent read. Closed by: see gap O above. |
| WebUI delivers the frontend's renamed parameters | C | session `webui-guard` (argument renaming) |

### test_character_content_definition.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Character File definition example has the current closed shape | C | `content_vectors` (definition SHA-256) |
| Shape errors at root and context containers with exact paths | C | `content_vectors` (definition cases with edits and diagnostics) |
| Semantics use the exact Ruleset and Setting declarations | C | `reusable_participant_vectors` (Character File parses on current and 0.3.0 SRD Lite) |

### test_character_creation_contract.py (7 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Creation contract and calculated character survive restart (declaration, schema hash, calculations); authored calculated field refused (`character_initial_state_calculated_field_authored`) | C | `package_library_vectors` (declaration contracts), `character_state_vectors` |
| Bad creation formula: draft check and install refuse alike (`character_initial_state_expression_invalid`), no candidate | C | `character_state_vectors`, `package_library_vectors` |
| Bundled SRD starter matches its declared calculations; resource shape errors; incomplete or illegal casting choices (`character_initial_state_rule_rejected`); Fighter Action Surge from class level; Evoker's two Savant choices | C | `character_state_vectors` (SRD Lite declaration with its twelve starters), `character_tool_vectors` (draft checks on the real SRD declaration, savant cases) |

### test_character_first_run_references.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Actual Lite runtime available to the character Builder: find, read at the excerpt, read_many, copy | C | `reference_reader_vectors` (reader over real admitted SRD archives), `source_tool_vectors` (find/read/read_many/copy) |
| Reference file over 16 MiB and index over 512 paths share package limits and page model (list 100, page 32,000, find past 16 MiB, copy large, search skips none, read lines) | Gap Q (closed) | Found: paging is proven on small sources only; no reference over 16 MiB or 512 paths. Closed by: see gap Q above. |

### test_character_profiles.py (6 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Profile save, edit, retry, retained snapshot; catalog payload; "does not match"; digest check; content definition example | C | `character_profile_vectors` |
| Invalid profile neither publishes nor echoes content; catalog keeps healthy entries, refuses tamper and unsafe roots | C | `character_profile_vectors` (`tamper`, `unsafe_root`, 256 limit) |
| Failed save never exposes a partial entry | Gap E (closed) | Found: no save failure in `character_profile_vectors`. Closed by: see gap E above. |
| Tools check, save, open and guard versions | C | `character_tool_vectors` (`character_profile_tools`) |
| Participant record v4 identity survives; v5 provenance is hashed (tampered hash refused) | Gap R (closed) | Found: not identified in `reusable_participant_vectors`. Closed by: see gap R above. |

### test_character_rules.py (7 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Effectful programs refused before execution ("private local variables"); nested rules cannot get mutation, randomness or external access (`character_initial_state_validation_invalid`) | C | `character_rules_vectors` `validate` |
| Rules share the runtime operation budget (`character_initial_state_validation_failed`); creation rechecks saved values (`character_initial_state_calculated_value_mismatch`); rules survive package storage and reopen and share Builder validation (`character_initial_state_rule_rejected`) | C | `character_state_vectors`, `reusable_participant_vectors`, `package_library_vectors` |
| Prepared rules recheck state and isolate aliased tables; read-only rule results projected; false conditions honoured before the program runs | Gap P (closed) | Found: no vector runs these runtime cases (the test's own rank/charge programs). Closed by: see gap P above. |

### test_compatible_character_copy.py (2 tests) and test_compatible_copy_rule_context.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Unchanged character gets a new exact binding, keeps rule context used by calculations, survives reload, source untouched | C | `reference_reader_vectors` `copy` group (`copy_compatible_character`), `reusable_participant_vectors` |
| Incompatible destination or rules need adaptation (`character_adaptation_required`, diagnostic at `initial_state_validation`) without writes | C | `reference_reader_vectors` `copy` group |

### test_conditional_schema_admission.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Conditional array prerequisites agree in both admission paths; uninterpretable composition refused; conditional and contains constraints still check campaign ownership (`cross_campaign_reference`, no private echo) | C | `schema_admission_vectors` |

### test_content_definitions.py (10 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Definitions return owned valid schemas and examples | C | `content_vectors` |
| Neutral Plan example passes contextual validation; malformed nested Plan records report paths | C | `campaign_plan_vectors` |
| Ruleset example and tokens pass draft validation; ambiguous or non-JSON YAML refused (`ruleset_source_yaml_invalid`) | C | `ruleset_source_vectors`, `ruleset_tool_vectors` |
| Interview example accepted and closed; duplicate members ("strict JSON"), later-question conditions ("only prior questions"), trailing newlines refused | C | `domain_records_vectors` |
| Builder history keeps the definition without publisher authority | C | `builder_turn_vectors` (`get_content_definition` tool turn) |

### test_content_inheritance.py (7 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| A Setting contains its unchanged Ruleset; install, reopen and export keep the lock; snapshot needs exact Ruleset bytes ("dependency hash"); a Ruleset must not declare a Setting | C | `bundled_vectors` (closures, dependency hash), `manifest_vectors` ("A Ruleset must not declare a Campaign Setting"), `install_vectors` |
| Campaign with a contained Ruleset survives portable export and recovery | C | `export_capture` / `recovery` vectors, session `webui-exports` |
| Customizing a snapshot leaves its source; picker and Builder use the Setting copy without installing the source; a Plan keeps its copies after a new source Ruleset is installed | C | `setting_snapshot_vectors`, `selection_vectors` (retained snapshots), `builder_reference_vectors` |

### test_coordinate_actor_references.py (5 tests) and test_coordinate_map_ui.py (6 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Manifest admits coordinate intent without grid binding; projection uses actual positions and omits hidden and inactive bodies (no GM secrets); map bodies bind to declared actor references; invalid, missing or hidden-duplicate references never fall back to body identity | C | `tactical_surface_vectors` (`actor_ref`, concealed bodies), `plan_admission_vectors`, `panel_layout_vectors` |
| Binding keeps the unsnapped 3D point; stale, hidden, invalid or derived intent refused; client cannot submit an actor reference | C | `player_action_binding_vectors`, `tactical_surface_vectors` |
| Actual owner panel dispatch resolves the actor and commits the exact coordinate intent; a non-combat map is absent and cannot commit | C | `panel_action_runs`, `action_sequence_runs` (`coordinate_map`, "not currently controlled"), session `campaign-panels` |

### test_early_campaign_ending.py (7 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Early-outcome format, flag type, ordinary ending rules ("required acts", "not declared", "Only one") | C | `campaign_plan_vectors`, `plan_reading_vectors` |
| Early outcome reaches the on-demand read and GM guidance ("requires_all_acts false", "leave unfinished acts ...") | C | `opening_messages_vectors`, `plan_reading_vectors` (`life-ended`) |
| Early ending choice and unplayed progress survive reopen (anchor, act number, no private text, "does not support") | C | `ending_choice_runs`, store `session_page_runs` |

### test_effective_interview_content.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Plan snapshot questions replace the current source; three contribution answers resume; reselecting a source invalidates contribution answers; absent optional contributions skip to name; Setting selection keeps its rules and Builder sources after a catalog refresh | C | `interview_content_vectors`, guided `advance_runs` / `ruleset_runs` (`ruleset_contribution`), session `library-commands` (`guided_campaign_contribution` each step, `contribution_sha256`) |

### test_engine_format_reference.py (1 test)

| Group | Class | Evidence |
| --- | --- | --- |
| GM discovers the exact spatial format through `read_campaign_reference` (`engine_format`) without a write; bound and traversal refused | C | `knowledge_read/rift_runs.json` (engine_format reads, "read bound"), `listing_vectors` (source enum with `engine_format`) |

### test_equipment_inventory_actions.py (5 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Form parameters bind only the visible controlled inventory owner ("not currently controlled"); unknown owner, missing input and unbound overrides refused; literal presentation queries no records | C | `player_action_binding_vectors`, `panel_action_runs` |
| Declared equipment literal survives every projection filter | C | `surface_source_vectors` / `campaign_panel_runs` |
| Dependency rebind preserves every other admitted manifest field | C | `content_read_runs` (`dependency_only_manifest_rebind` through the stale-binding reads) and rules_update `rift_runs.json` (rebinding) |

### test_fc_recovery_composition.py (1 test)

| Group | Class | Evidence |
| --- | --- | --- |
| One Lite campaign: combat, interruption, compaction, export and later play | C (composed) | each step proven separately: sessions `srd-mechanics-turn`, `stop-redirect`, `compact`, `webui-exports`, `reopen`; no single run chains all five on one campaign |

### test_gcs_message_presentation.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Interruption retry card renders once with truthful copy on repaint (JS renderer) | C | `tests/frontend_stop_resume_journeys.browser.cjs` (retry card) |
| Saved interruption notice records `saved_changes`, survives reopen (owner) | C | `player_projection_runs` (`saved_changes`), sessions `fail-retry`, `reopen` |
| Response blocks keep order, escape text, NPC dialogue labels, legacy fallback (JS renderer) | Gap T (closed) | Found: no Node test checks block ordering and escaping; port to tests/*.cjs. Closed by: see gap T above. |
| Composer sends one typed turn and clears only the accepted draft | C | `tests/frontend_saved_sessions.test.cjs` (drafts, `ooc_text`) |

### test_gm_hotfix_upgrade.py (7 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Recovery wording ("Treat this update as one-way", "Export the campaign first", no "keeps your current progress") | C | rules_update `srd_runs.json`, `rift_runs.json` |
| Reviewed input changes keep authority fences (`changed_input_choices`, `changed_model_guidance`); only an initial literal false retires an admitted contract (`retired_unavailable_actions`); a saved pending queue invalidates review without rewriting it | Gap U (closed) | Found: `changed_model_guidance` recorded once; `changed_input_choices`, `retired_unavailable_actions` and the pending-queue conflict are not. Closed by: see gap U above. |
| Upgrading the actual published Alpha4 Lite closures: custom Setting files kept, invalid manifest fields healed on review and adoption, reopen | Gap U (closed) | Found: `srd_runs.json` upgrades a synthetic 0.3.13-test closure, not the published Alpha4 ones. Closed by: see gap U above. |

### test_gm_reference_bounds.py (6 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Actual 192 KB Classes source searchable and read in bounded excerpts (<= 64 KiB), no bodies in matches, no write | C | `knowledge_read/srd_runs.json` (Classes reads, "read bound"), `knowledge_search_vectors` |
| Direct large reference returns an explicit continuation; reference reconstructable from pages | C | `knowledge_read` runs (`truncated`, continuation offsets) |
| Eight long Markdown headings do not expand search replies (`#text/` paths, labels <= 200) | C | `knowledge_search_vectors` |
| Excerpt paths reject escape and invalid offsets | C | `knowledge_read` runs |
| Admitted index over 2,048 files: searchable with explicit unavailable sources (`entry-2049`, `unavailable_count`) | Gap V (closed) | Found: `unavailable_count` recorded, but no index over 2,048 files. Closed by: see gap V above. |

### test_guided_campaign_draft.py (9 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Interview contribution restricted, typed answers validated; Rift Plan has no test-authored question | C | `domain_records_vectors`, `interview_content_vectors`, `bundled_vectors` (Rift contribution None) |
| First click creates an unbound draft without a turn or user message; advance, revise, review, bind, begin, plan, handoff revisions; DM opening ("Ready to Begin", `SYLVIA_GM_OPENING_TASK`, application-owned start signal) | C | guided `draft_runs`, `advance_runs`, `finalize_runs`; `opening_messages_vectors` |
| Token limit preserves the Campaign Draft ("Campaign Draft was preserved") | C | `context_fit_vectors` |
| Reviewed derived Plan saves as an immutable reusable sibling without private requests or player boundaries; subflow saves it without rebinding the draft | Gap W (closed) | Found: `reusable_plan_vectors` save Rift siblings from the bundled Plan only; session `library-commands` records `save_reusable_campaign_plan` refused (no Derived Plan). Closed by: see gap W above. |

### test_import_repair.py (5 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Package repair stages once (bound replay keeps edits) and materializes through full admission; Plan repair unfolds the snapshot, keeps identity, setup and unknown fields for the Builder; source unchanged | C | `import_repair` repair vectors (package and Plan workspaces, staging, edits, materialize valid and broken, files compared) |
| Stage refuses source changes and a different binding ("bound source", "changed"); unsafe members and an unsafe nested snapshot are not repairable | C | same vectors (each staging refusal, unsafe nested snapshot) |

### test_import_repair_session.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| A failed import is offered as repairable (no machine path), becomes a saved repair chat only on request, survives restart, original kept | C | session `import-repair` (offers, start, replay, Plan repair chat, staged drafts compared), `webui_file_vectors` (`repairable`) |
| The repair chat checks, fixes and publishes (package; Plan with its contained Setting, discovered, `setup_ready`) | C (composed) | repair tools in `plan_tool_vectors` (`import_repair_tools`), materialize in the repair vectors, discovery in `source_tool_vectors` (`setup_ready`); no session runs the Builder fix-and-publish turn end to end |

### test_import_resource_bounds.py (12 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Source read stops at the total limit (`archive_limit`); excess members and expansion refused before allocation; unbounded codecs refused ("compression") | C | `archive_handler_vectors`, `archive_vectors` |
| Bounded directory keeps valid comments and ZIP64; recovery preflight accepts an optional ZIP64 footer; members counted when the footer lies | C | `zip_info_vectors`, `zip_stream_vectors`, `archive_validation` (store tests) |
| Desktop recovery refuses deep JSON cleanly ("Try another export"), owner stays usable; Plan rejection distinguishes an invalid archive ("Store or Deflate") from a missing file | C | `recovery_runs`, session `package-install` / `webui-package-upload` |

### test_initial_character_state.py (12 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Contained rules calculate from Setting choices without changing them; ordered derived scalars keep inputs; missing input (`character_initial_state_input_missing`, exact path), wrong authored type (`schema_invalid`, no value echoed), authored calculated field, saved mismatch, complete saved state verifies untouched, missing indexed input not null and conditions short-circuit, invalid formulas, authored input definition excludes calculated fields, declared collection copied, overlapping parent/child (`calculation_invalid`) | C | `character_state_vectors` (synthetic declaration and SRD Lite), `package_library_vectors` (`calculation_invalid`) |

### test_installed_notice_preview.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Installed legal notices readable with exact bytes after reopen; binary or unclassified paths refused (`package_preview_unsupported`) | C | session `package-reads` (`package_candidate_text`), `owner_close_reads.json` |

### test_integration_seams.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Character chat and No Ruleset play (and a structured Plan) share one owner without crossing state | C (composed) | sessions `character-chat` and `ruleless-turn`; chats live in `character-chats/` files and play in the campaign database, each compared in its own session; no single session runs both |

### test_interview_lifecycle.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Draft retry keeps one Interview and its model; idempotency conflict | C | guided `draft_runs` (exact replay, conflicting replays) |
| Default Interview title follows the saved name and respects a manual rename, through archive and restore | C | store `campaign_index` vectors (Interview titles), `lifecycle_runs` (guided Drafts renamed, archived, restored) |
| Unfinished Interview rename, archive, restore and bind survive restart; no turns | C | `lifecycle_runs` (three guided Drafts), guided `finalize_runs` |

### test_inventory.py (8 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Partial loan, return and sale keep exact quantities; malformed holdings refused; distinct objects and stacks; named currencies never convert; invalid transfer refused | C | `domain_records_vectors` (inventory with transfers: "distinct object", "must stack", "cannot convert") |
| Ruleset inventory binding validates the projection shape ("shared character") | Gap X (closed) | Found: not recorded. Closed by: see gap X above. |
| Projection shows loans and owned storage without private details; player visibility independent of character knowledge | Gap X (closed) | Found: no vector projects holdings (owner, holder, carried, owned). Closed by: see gap X above. |

### test_knowledge_search_pages.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Byte-limited pages keep every reference identity in order; invalid continuation (`campaign_knowledge_offset_invalid`); unrepresentable metadata explicit; empty and completed pages terminal | C | `knowledge_search_vectors`, `knowledge_read/rift_runs.json` |

### test_library_source_copy.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Plan Builder copies an incoming Ruleset file and its editable record before editing (no content echoed, closure and package named), then edits and searches it | C | `source_tool_vectors` (`library_source_copy_tool`), `builder_tool_vectors` (edit, search) |
| Changed, foreign, invalid, denied and stale inputs refused without writing (`library_source_copy_changed`, `_unavailable`, `_path_denied`, `stale_file`) | C | `source_tool_vectors` |

### test_library_sources.py (2 tests; one documented as a third case)

| Group | Class | Evidence |
| --- | --- | --- |
| Saved Plan Builder reads a standalone update without replacing its launch sources; bad paths and unsupported search refused (`library_source_query_unsupported`); paging | C | `source_tool_vectors` (`library_source_tool`), `library_source_vectors`, `library_store_vectors` |
| Candidates list source kinds; a foreign Setting neither hides nor travels with its compatible Ruleset | C | `library_source_vectors` |
| Builder adopts a Ruleset from a candidate carrying another Setting, keeping the selected Setting; refused when it cannot "retain the logical Setting" | Gap Z (closed) | Found: adoption not identified in the vectors; the refusal text is unrecorded. Closed by: see gap Z above. |

### test_lite_frontend_projections.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Package fields follow the catalogue (spell categories without a school omitted); the owner projects committed totals and caster categories without mutation (`order_values`) | C | `manifest_vectors` / `plan_admission_vectors` (`spell_categories`), `action_sequence_runs` and session `campaign-panels` (`order_values` projections) |

### test_mechanical_inventory.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Invalid inventory declarations fail package admission | C | `package_library_vectors` (inventory declaration contracts) |
| Fallback inventory rejected while a Ruleset owns inventory | C | `campaign_file_srd_runs` ("active Ruleset inventory") |
| Ruleset-owned inventory reference (`mode: ruleset`, `update_tools`, state binding); an unavailable mechanic does not reactivate the fallback panel; reopen | Gap Y (closed) | Found: `update_tools` / `"mode": "ruleset"` unrecorded. Closed by: see gap Y above. |

### test_migrated_plan_lifecycle.py (7 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Every bundled Plan has Ruleset-specific lifecycle coverage (SRD vs Riichi sets) | C | `plan_catalogue_vectors` (repository collection with bindings) |
| Each migrated Plan starts, saves, reopens, exports, recovers with story equivalence | C (composed) | logic proven on several Plans (`selection_vectors`, `party_vectors`, guided `finalize_runs`, `export_capture`, `recovery_runs`); every Plan's data validated in `plan_catalogue_vectors`; no run starts all sixteen |
| Retained Rift validates its owned world (279 hashes, fixed advancement); direct selection installs its owned closure; Builder references keep hidden owned sources ("Plan reference is unavailable"); legacy reusable copy resolves its exact snapshot ("exact packages are unavailable", "retained packages are unavailable") | C | `plan_snapshot_vectors`, `selection_vectors` (retained Rift), `builder_reference_vectors` (`srd-retained`), `reusable_plan_vectors`, `plan_catalogue_vectors` |

### test_network_graph_ui.py (6 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Manifest admits the network renderer with a closed binding vocabulary ("declared format"); projection omits hidden topology, functions and unverified physical ids; dynamic selections validated (stale, `remote_function`); cross-surface binding reuses identity and disappears with the device | C | `app_leaves_vectors` (`network_graph` projection and selections, `physical_binding`, `network_bindings`), `plan_admission_vectors` |
| Network action uses the current controlled actor and keeps it after reopen; packaged graph discovers, operates, reopens and refuses a stale selection (`panel_action_invalid`) | C | `campaign_panel_runs` (`remote_function`), `panel_action_runs` |

### test_no_rules_interview.py (1 test)

| Group | Class | Evidence |
| --- | --- | --- |
| No-rules Interview reaches a saved narrative campaign without a package; repeat start; long Plan read back in bounded pages; reopen | C | guided `finalize_runs` (No Ruleset Draft through its Interview and finalize), session `ruleless-turn`, `knowledge_read` runs (paged references) |
| Repeat start through the owner handler | Gap J (closed) | Found: (see J). Closed by: see gap J above. |

### test_no_ruleset_campaign_plans.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| No Ruleset Plan validates against its own world; Ruleset content and unresolved world refused; Ruleset-bound Plans validate as before | C | `campaign_plan_vectors` |
| No Ruleset structured Plan journey: Builder writes the Plan, GM context seeds it (ruleless guide), tools include plan progress and reveals, reopen recalls | C (composed) | `plan_tool_vectors`, `opening_messages_vectors` (ruleless guide), `listing_vectors` (tool schemas), session `ruleless-turn` |

### test_nullable_schema_admission.py (6 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Null slot keeps shape constraints; present object still validated; nested owner cannot reference another campaign ("outside"); broader type unions refused; array constraints and null enum explicit | C | `schema_admission_vectors` |

### test_owned_package_updates.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Rules update keeps a shared world dependency once; conflict with a Setting-owned dependency refused | Gap AA (closed) | Found: Rust has the refusal (`package_snapshots.rs:340`); not recorded. Closed by: see gap AA above. |
| New Setting owns updated rules, declarations and support files; Plan adopts a complete source and keeps custom declarations, then plays and imports | Gap AA (closed) | Found: `setting_snapshot_vectors` cover selection and reselection, not an owned update with changed rules. Closed by: see gap AA above. |

### test_package_content_definitions.py (4 tests) and test_package_subformat_content_definitions.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Manifest, content declarations, portable export and Plan bundle definitions match their parsers and codecs; examples parse; closed and conditional errors refused | C | `content_vectors` (every definition by SHA-256 and its cases), `package_library_vectors`, `campaign_archive` / `export_writer` vectors, `plan_bundle_runs` |

### test_package_record_diagnostics.py (1 test)

| Group | Class | Evidence |
| --- | --- | --- |
| Malformed copied record names file, line and column, never values or machine paths (`package_record_json_invalid`), draft preserved | C | `package_record_edit_vectors` |

### test_package_update_rejections.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Record cannot change the saved id ("cannot change id"); dependency must match the saved closure; stale exact source closure ("Source selection changed") | C | `package_record_edit_vectors`, `setting_snapshots/vectors.json` |

### test_panel_starting_layout.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Layout parsing and limits | C | `sylvia-domain` `panel_layout_vectors` (synthetic layouts and limits) |
| Ruleset-authored layout admitted (`panel_workspaces.v1`), retained, projected with its known panels after restart; invalid layout, unsupported placement or host capability refused at admission | Gap AB (closed) | Found: every `campaign_panel_runs` projection has `layout: null`; admission with a layout not recorded. Closed by: see gap AB above. |

### test_pes44_native_profile_contract.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Asset digest needs an exact SHA-256; native draft errors tell the Builder what to repair without private text; rich section edit, copy and reopen keep the source; large lore retrieved by id without truncation ("64 KiB") | C | `character_profile_vectors`, `character_tool_vectors` (section reads, `played_history`, lore by id) |

### test_plan_bundles.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Import into an empty library keeps sources, repeat import is the same, later Builder reads them | C | `plan_bundle_runs` (Plan install twice, files compared), `builder_reference_vectors` (saved Plan reference) |
| Bundled Plan export keeps the party setup (stale export refused) and starts from its saved copy (Tavin Bell) | C | session `plan-export` (stale digest refused, built-ins exported), `selection_vectors` / `party_vectors` (fixed Player Character), guided `finalize_runs` |
| Invalid bundle publishes neither Plan nor packages; no escape | C | `plan_bundle_runs` (damaged Plans: not a ZIP, extra member, missing snapshot, wrong format, unreadable, bzip2, snapshot not a ZIP) |

### test_plan_draft_check.py (1 test)

| Group | Class | Evidence |
| --- | --- | --- |
| Plan check uses edited contained characters and requirements without publication (`required_characters_ready`, `character_validation_errors`) | C | `plan_snapshot_drafts/vectors.json`, `plan_tool_vectors` |

### test_plan_network_admission.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Hidden graph checked without revealing it; malformed or dangling graph refused (`plan_network_graph_invalid`, exact path, no echo); explicit null graph refused; snapshot admission uses graph validation | C | `plan_admission_vectors`, `plan_snapshot_vectors` |

### test_plan_party_placement.py (1 test, parametrized)

| Group | Class | Evidence |
| --- | --- | --- |
| Unusable party placements refused without changing the Plan ("too few starting placements", "conflicting identities", "must belong", "reserved canonical channel") | C | `rift_vectors`, `campaign_plan_vectors`, guided `party_runs`, `app_leaves_vectors` |

### test_plan_snapshot_cache.py (1 test)

| Group | Class | Evidence |
| --- | --- | --- |
| Exact snapshot reuse still refuses a changed Plan | C | `plan_snapshot_vectors` (`validate_plan_snapshot` with changed Markdown) |

### test_plan_snapshot_publication.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Publication reports fields to the Builder (`campaign_plan_invalid`, file, path, guidance, no private value); added-content rejection names the declaration and link | C | `plan_tool_vectors`, `campaign_plan_materializer_vectors`, `package_library_vectors` ("content declarations") |
| Builder publishes owned world and rules, refuses a broken runtime (`package_runtime_invalid`), repeat is the same; export and import keep the snapshot | C (composed) | `campaign_plan_materializer_vectors`, `package_library_vectors`, `plan_bundle_runs`, session `builder-chat-turn` |

### test_plan_spatial_admission.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Present, null and absent tactical scenes checked at snapshot admission (`grid.origin` paths); Ruleset without a tactical surface gains no map requirement; draft warns on offset occupied props ("reserves 4 grid cells") without changing geometry | C | `plan_admission_vectors`, `plan_snapshot_vectors` |

### test_plan_state_admission.py (10 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Valid private state checked without mutation or invented defaults; invalid private state has corrective paths without values (`plan_starting_state_invalid`); required state cannot be omitted or supplied by another namespace; malformed reference declarations refused | C | `plan_state_vectors`, `plan_snapshot_vectors` |
| Owned record edits keep sources and identity; removing a selected source record refused ("Builder package record fields do not match the saved package") | C | `package_record_edit_vectors` |
| Required-state host contract (`required_starting_state.v1`) derived on record edits that weaken or strengthen it and enforced at admission; unenforceable declarations refused; normal Plan snapshot checks its exact retained package (`private_cost`); Builder keeps the starting-state requirement | Gap AC (closed) | Found: `required_starting_state.v1` and these cases are unrecorded. Closed by: see gap AC above. |

### test_prepared_campaigns_current.py (1 test)

| Group | Class | Evidence |
| --- | --- | --- |
| Prepared parties load against the shipped Plans | C | `ready_campaigns` vectors and session `ready-campaigns` (prepared catalog with parties) |

### test_public_lite_descendants.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Every public Lite Plan selects the current exact mechanics (17 public Plans, 117 spells, runtime bytes) | C | `plan_catalogue_vectors`, `selection_vectors`, `bundled_vectors` |
| Public descendant refuses a wrong binding or missing required state | C | `plan_snapshot_vectors`, `plan_state_vectors` |
| Public Interview finalizes every prepared party route and reopens | C (composed) | guided `finalize_runs`, `party_vectors`; logic per route proven, not every route run |
| Launched descendant map uses current rules: availability, preview cost, "Preview and confirm", size-rank refusal, receipts, stale preview | lane 2 subject (panel actions and movement rules); evidence in lane 2's `panel_action_runs` / package-mechanic recordings |  |

### test_ready_campaigns.py (6 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Four parties locally playable and reopen without roster construction (state, resources, inventory, replay, index) | C | session `ready-campaigns` (each of the four started, a replay, the index and a snapshot; Plan copies compared), `ready_campaigns/catalog_vectors.json` |
| Second copy and customization keep templates and progress | C | session `ready-campaigns` (editable copies, changed customization refused) |
| Invalid ready content fails before campaign creation | C | `catalog_vectors.json` (damaged inventories), session (changed and unknown template refused) |
| Interrupted start (failure mid-start) resumes the same copy and keeps the real selection | Gap AD (closed) | Found: the session's "stopped by its fence" is not a mid-start failure. Closed by: see gap AD above. |
| Owner transport loads ready state without resolving a provider | C | session `ready-campaigns` (stand-in configured, local start) |

### test_required_character_completion.py (1 test)

| Group | Class | Evidence |
| --- | --- | --- |
| Required-party completion exposes the Setting's schema, refuses unusable edited files naming the file ("guide at characters/guide.json"), keeps the original, then saves a selectable Plan with campaign-ready required characters | Gap AE (closed) | Found: the message and this check are unrecorded (plan publication with required character files). Closed by: see gap AE above. |

### test_reusable_library_deletion.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Dispatch deletes the exact entry; campaign, chat and sibling kept; changed entry refused ("changed; refresh"); inexact confirmation and linked library root refused | C | `reusable_participant_vectors`, `reusable_plan_vectors` (delete, confirmation, links), session `library-commands` (`delete_reusable_library_entry` fences) |
| Cleanup failure keeps the record (participant) or restores the catalog entry (Plan) for an exact retry ("restored for retry") | Gap AF (closed) | Found: no deletion fault recorded. Closed by: see gap AF above. |

### test_reusable_participants.py (11 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Rift party options keep the saved source profile without private fields | C | `rift_vectors` (reusable sets), `participant_catalog_vectors` |
| Closed-schema companion saves and reloads; owner-local participants survive restart and materialize the exact selection; party refusals (`campaign_plan_custom_companion_count_invalid`, `campaign_plan_fixed_player_required`, `campaign_plan_party_exceeds_ruleset`, "selection is unavailable") | C | `reusable_participant_vectors`, `rift_vectors`, `party_vectors` |
| Unscoped originals grandfathered only to Severed Lands (sparse profile) | C | `participant_catalog_vectors`, `rift_vectors` (sparse) |
| Profile is part of the verified identity ("content hash") | C | `reusable_participant_vectors` |
| Version 3 authored character keeps identity and profile; version 2 readable but cannot enter a new campaign | Gap R (closed) | Found: participant record versions 2 and 3 not identified in the vectors. Closed by: see gap R above. |

### test_reusable_plans.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Generic Plan keeps exact validated content and bindings (no setup id, record v2, replay, "bindings do not match") | C | `reusable_plan_vectors` (each validator, setup and contribution) |
| Rift save keeps generalization and setup routing (private boundary and party removed) | C | `reusable_plan_vectors` (Rift siblings, `texts`: `_strip_section` and retitling) |

### test_rich_character_profiles.py (8 tests) and test_rich_profile_tools.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Rich save, reopen and copy keep meaning and v1 identity; minimal and empty distinct; invalid never publishes; native assets refuse unsafe or ambiguous references | C | `character_profile_vectors` |
| Card import mappings, original kept, inert foreign controls (`preserved_only`), invalid card actionable, unsafe asset and "Ambiguous" refused, V3 lore regex flag ("Missing V3 lore field") | C | `card_vectors.json` `previews` |
| Builder section reads and edits, publish `stale_file`, import contract, stale import, path denied (`character_profile_path_denied`); desktop preview captures the original and refuses tamper | C | `character_tool_vectors`, `card_vectors.json` `lifecycle` |

### test_rift_size_rank_contract.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Rift encounter and Plan keep the source-declared size (rifthound); public Rift start saves it and reopens without recalculating; retained legacy snapshot keeps its bindings and missing size | C | `plan_snapshot_vectors`, `campaign_plan_materializer_vectors`, `rift_vectors` (materialized initial state) |

### test_riichi_quick_test_plan.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Bundled one-match Plan: included player "You", no companions, match format in GM guidance, default discovery keeps an authored Plan | C | `selection_vectors` / `party_vectors` (Riichi Plan), `plan_catalogue_vectors` |
| The deal itself (hands, seats, scores) | lane 2 subject (Riichi rules); in lane 2's package-mechanic recordings |  |

### test_ruleset_design_system.py (11 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Gameplay support uses installed resolution claims; checked-in SRD has one canonical group order gate | C | `package_library_vectors` / `ruleset_source_vectors` (gameplay support), `bundled_vectors` (the SRD record and runtime byte for byte) |
| Compact source expands a family, keeps private mechanics private, declares each spatial capability, returns actionable diagnostics (`ruleset_source_missing_field`), refuses ambiguous or undeclared authoring | C | `ruleset_source_vectors` (mechanic families, private mechanics, procedures, required features, edits) |
| Installed Rulesets browsable, exportable and comparable (public actions, private mechanics, support counts, `same_closure`, reinstall) | C | session `package-reads` |
| Opportunity reaction binds and executes from its pending trigger; group encounter keeps a companion in initiative; short rest Hit Die heals | lane 2 subject (runtime execution of the compiled source); the binding declarations are C in `ruleset_source_vectors` |  |

### test_ruleset_draft_checks.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Valid draft check is read-only and does not publish; invalid runtime matches install rejection (`package_runtime_invalid`) before store writes; source diagnostics identical in check and publication (`builder_ruleset_source_invalid`); Builder round trip without publisher authority | C | `ruleset_tool_vectors`, `package_library_vectors`, `builder_turn_vectors` (`check_ruleset_draft` turn) |

### test_ruleset_source_effects.py (13 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Literal effect examples cover dispatch and declarations; literal compact effects validate, compile and install; unsupported literal names fail at the compact source with diagnostics | C | `ruleset_source_vectors`, `package_materializer_vectors` |
| Compact trigger needs a matching procedure at runtime admission ("trigger has no matching procedure") | C | `package_runtime_vectors` (lane 2) |
| Compilation keeps bodies for the runtime's own rejection; family tokens expand nested calls, triggers and branches; procedure shapes and executables refused at admission with source paths; procedure-only features discovered; no-procedure source keeps its previous runtime bytes | C | `ruleset_source_vectors` (families, procedures, features), `package_runtime_vectors` (runtime rejections) |
| Compact procedures execute nested branches, calls and triggers | lane 2 subject (runtime execution) |  |
| Compact state declarations derive exact host features; required flag must be boolean | Gap AC (closed) | Found: `state_schemas` appears once in `ruleset_source_vectors`; derivation and the non-boolean refusal unrecorded. Closed by: see gap AC above. |

### test_ruleset_test_provider.py (5 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Scripted provider runs the real MCP action and narration path; script failure keeps its type ("after the saved script ended"); rejected arguments observed before a corrected action; an operation expected to be withheld fails before execution; unused script does not pass | C | `ruleset_test_vectors` (provider and runner cases), `ruleset_test_runtime_vectors` |

### test_ruleset_test_scenarios.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Saved cases survive materialization and change the candidate identity; invalid case refused without changing the draft; ambiguous or non-finite JSON refused; duplicate cases and empty assertions are not valid tests | C | `domain_records_vectors` (`parse_ruleset_tests`, `validate_ruleset_tests`), `package_materializer_vectors`, `ruleset_tool_vectors` |

### test_ruleset_test_worker.py (14 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Coverage outcomes: `missing_tests`, `incomplete_coverage` (`missing_rejections`, `missing_preconditions`, `missing_actions`, `unproven_claims`, `missing_handoff`), wrong outcome reports expected, actual and step, reported dice bonus fails then passes | C | `ruleset_test_vectors`, `ruleset_worker_vectors` |
| Worker runs several turns with exact dice without reseeding the parent; direct panel action through the real player-action owner; participant reference loads; rejection then success in the real loop; narration withheld until the GM decision | C | `ruleset_worker_vectors`, `ruleset_test_runtime_vectors` |
| Nested worker error names the rejection without raw runtime data; worker termination returns an unfinished result | C | `ruleset_test_vectors` (`_failure_message`), `ruleset_tool_vectors` (`cancelled`) |

### test_setting_character_composition.py (2 tests), test_setting_character_parser.py (4 tests), test_setting_character_requirements.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Setting world data composes with Ruleset character mechanics and survives restart (`setting_character_data_schema_invalid`, `participant_artifact_invalid`, complete state, static character) | C | `character_tool_vectors`, `starter_vectors`, `rift_vectors` ("Glass Harbor"), `reusable_participant_vectors` |
| Invalid Setting requirements refused before candidate publication | C | `package_library_vectors` / `install_vectors` |
| Parser: exact non-D&D profile and mechanics; wrong identity, sparse or prose-only files and missing envelope refused | C | `reusable_participant_vectors` (`parse_setting_character`) |
| World-field validation: declared nested extensions, required/undeclared/wrong-type refused without values, missing contract allows only empty data, duplicate/bool/unsupported schemas refused | C | `setting_snapshots/vectors.json`, `character_tool_vectors`, `app_leaves_vectors` |

### test_setting_draft_check.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Valid check keeps workspace and catalog (`contained_ruleset` checked); knowledge rejection names the editable file ("sorted keys"); bad requirements match install diagnostics without publication | C | `setting_snapshots/vectors.json`, `package_materializer_vectors`, `manifest_vectors` |

### test_setting_publication.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Builder publishes a Setting, stale closure refused ("Source selection changed", `$.expected_closure_sha256`), repeat same, Interview refreshed with selection aliases, export and import | C | session `builder-chat-turn` (publish Setting), `setting_snapshots/vectors.json`, `creation_catalog_vectors` (`selection_aliases`) |
| Customization keeps source files and refuses broken rules ("runtime admission") | C | `setting_snapshots/vectors.json`, `package_library_vectors` |

### test_setup_catalog_loading.py (6 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Setup catalog defers participant construction (call-pattern checks, roster never built for empty metadata) | NA | Python's lazy-loading call pattern (performance); the catalog's content is what players see, and that is compared |
| Metadata-only setup keeps saved-character repair warnings ("Saved character unavailable", "Repair a copy in Builder", no private value); complete discovery stays complete | C | `creation_catalog_vectors` |

### test_srd_lite_character_compatibility.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Retained exact Character File migrates on read with source provenance, source untouched; unknown or invalid old contract refused; current character keeps exact state without migration | C | `srd_lite_compat_vectors`, `reusable_participant_vectors` (`legacy`: Lite 0.3.0 fixture and its retained identity) |

### test_srd_lite_character_integration.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Rebound Tavin fixture verifies against the admitted Lite declaration (equipment AC, speed, stealth); inconsistent equipment state refused with its code | C | `reusable_participant_vectors` (Tavin parses on current and 0.3.0 declarations), `character_state_vectors` (verify on the SRD declaration) |

### test_srd_lite_plan_composition.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Sixteen portable Plans with exact Setting closures (three variants), policies and parties kept; bare or wrong closure refused; chooser uses the exact portable snapshots; non-snapshot Plan keeps the full SRD source path | C | `plan_catalogue_vectors` (repository collection, `bundled_plan_files`), `selection_vectors`, `plan_snapshot_vectors` |

### test_srd_starting_grants.py (7 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Ruleset-owned Second Wind cannot be authored (`character_initial_state_calculated_field_authored`); origin grants reach the Builder and survive reopen | C | `character_state_vectors`, `character_tool_vectors` (origin feats, skill guidance) |
| Second Wind follows the canonical bands across Fighter levels; Fighter later in a multiclass list; non-fighter gets zero; choices outside canonical bounds and duplicate proficiencies refused | Gap AG (closed) | Found: `character_state_vectors` reach Fighter levels 0 and 1 only. Closed by: see gap AG above. |

### test_starter_builder_copy.py (2 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| A built-in starter opens in the Builder through a character copy launch (stale copy refused, `stale_character`), edits, checks and publishes an independent copy; source unchanged | C (composed) | session `creation-subflows` (`character_copy` launch checks), `character_tool_vectors` (open, check, publish), `reference_reader_vectors` (`copy`) |
| A campaign inventory edit cannot change the starter or another campaign | C | `campaign_file_srd_runs` (character updates scoped to the campaign) |

### test_starting_character_choices.py (1 test)

| Group | Class | Evidence |
| --- | --- | --- |
| Plan placement checks final choices ("Prepared spells", `character_initial_state_schema_invalid`, `plan_starting_state_invalid` at a milestone) without resetting starting injury | C | `character_tool_vectors`, `plan_state_vectors`, `party_vectors` (materialized state) |

### test_sylvia_gm_identity.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Project and Tauri configuration identity (pyproject, product name, bundle id, sidecar, icons) | NA | build configuration, unchanged by the port |
| Structural identifiers exact; old package ids, unsupported features and record formats fail closed | C | `manifest_vectors` ("Package engine feature is unsupported", "Package compatibility"), `campaign_archive` vectors (format id) |
| Product surfaces reject the retired identity; the frontend presents Sylvia without a Pneuma co-brand | Gap T (closed) | Found: port as Node checks on the frontend (and a text scan of shipped files). Closed by: see gap T above. |

### test_weekend_candidate.py (1 test, local and private)

| Group | Class | Evidence |
| --- | --- | --- |
| The phase-one shell (`tests/weekend_candidate_lite.cjs`) runs against the real Lite owner and WebUI, local and private HTTPS mode | Gap AH (closed) | Found: the journey runs against Python's host only; run it against `sylvia-gm --webui` (local and `--webui-remote-origin`). Closed by: see gap AH above. |

### test_builder_character_files.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| File-backed character commands match the inline tool, capture bytes before the callback, refuse a stale file; invalid, stale, denied or missing files never publish; a file cannot override inline authority | C | `character_tool_vectors` (`participant_file_tool` cases: `participant_file_invalid`, `stale_file`, callbacks recorded) |

### test_builder_reference_copy.py (4 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Full copy of a large source (bytes_written over 32,000, no content echoed), stale replacement refused, retry with the observed version; workspace guards (`reference_copy_path_denied`, nothing read); unlisted source refused; edit with the copy's version without rereading | C | `source_tool_vectors` `reference_copy` cases (LONG source over 9,000 code points, stale, denied, unknown path, workspace files compared) |

### test_builder_skill_resources.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Ruleset skill points to the loadable executable definition; 24 content definitions; focused section values (`package_runtime`, `ruleset_source`) | C | `builder_foundation_vectors` `skills` (every skill and reference text by SHA-256), `sylvia-domain/tests/content_vectors.rs` catalogue (SHA-256 of all 24 definitions), `character_tool_vectors` content-definition sections |
| Skill loader refuses a missing workflow | C | `builder_foundation_vectors` `skills` (unknown skill and reference) |
| Skill loader refuses a reference that disappears after the catalog read (`skill_reference_unavailable`) | NA | Rust compiles the skill texts into `builder_texts.json`; no file is read at load time, so the reference cannot disappear |

### test_campaign_plan_draft_completion.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Draft helper keeps authored endings in structured and readable copies; requires non-empty endings; an incomplete required policy drafts but cannot publish (`$.initial_state.mechanics`) | C | `plan_tool_vectors` (draft helper `draft_ready`, refusals, publish validation errors) |

### test_ruleset_test_tool.py (3 tests)

| Group | Class | Evidence |
| --- | --- | --- |
| Runs the current draft without changing source; success invalidated after an edit (closure changes) | C | `ruleset_tool_vectors`, `ruleset_test_vectors` |
| Other session work cancels a running sandbox (`cancelled`) | C | `ruleset_tool_vectors` / `ruleset_worker_vectors` (cancelled status) |
| Publication rechecks the exact candidate (`missing_tests`, `expected_closure_sha256`) and preserves a failed revision | C | `ruleset_tool_vectors` (`missing_tests`), session `builder-ruleset-publish` |

### test_builder_search_files.py (5 tests, from lane 3)

| Group | Class | Evidence |
| --- | --- | --- |
| Search in a selected file or directory keeps relative results; missing path refused; long line is an explicit excerpt (`content_complete` false), source unchanged; oversized files reported (`file_oversized`, `skipped_oversized_files`) | C | `builder_tool_vectors` (Windows and Linux), `source_tool_vectors` |

### test_package_archive_streaming.py (3 tests, from lane 3)

| Group | Class | Evidence |
| --- | --- | --- |
| Admitted reads stream bounded chunks (<= 64 KiB) with exact bytes and hash; changed archive bytes still need admission ("admission failed") | C | `sylvia-domain/tests/archive_vectors.rs` (chunked reads), `archive_handler_vectors` |
| Many reads do not reparse the ZIP directory | NA | Python's shared parsed-directory cache (performance); no observable output |
| Interleaved and concurrent streams stay independent; a closed stream refuses | NA | Python exposes open stream objects over one archive; Rust reads a member through one `read_chunks` call with no open handle to interleave |

### test_alpha_04_srd_source_authority.py (1 test; from lane 5, 30 Nov)

| Group | Class | Evidence |
| --- | --- | --- |
| The shipped SRD Lite package record names SRD 5.2.1 by its PDF hash (`sylvia.srd-lite.bg3`, `source_sha256`, `content_declarations`) with no legacy `dnd-5e-srd` path | Gap AK (closed) | Found: Rust replays read the record's hash (`knowledge_read` `srd_runs`), but a regenerated vector would follow an edited record; nothing pinned the provenance itself. Closed by: see gap AK above. |

### test_bundled_catalog_reuse.py (1 test; from lane 5, 30 Nov)

| Group | Class | Evidence |
| --- | --- | --- |
| Each read returns caller-owned rows: editing a returned row, top-level or nested, leaves the next read unchanged | C | `content_catalog_vectors.rs` `run` edits the first row and clears the last, then compares the next read with the first, on all 7 cases |
| Repeated reads reuse the bundled packages the first read validated (no rebuild), and the Rift authority is unchanged | Gap AL (closed) | Found: `BundledPackages` keeps them in `OnceLock`s, but no test showed a second read needing nothing rebuilt. Closed by: see gap AL above. |

## Rules files from lane 2's list

Lane 1's 77 rules files (`test-audit/lane-2.txt` lines 107 to 183), classified with lane 2's recordings of what each test passes to the engine (`package_mechanic_runs` and the others named below), which replay identically in Rust. The engine side of a test is evidenced by those recordings; owner-side assertions (persistence, reopen, retry, projections) by the owner evidence named per row.

| Rows (situation groups) | Count |
| --- | --- |
| covered | 62 |
| not applicable | 7 |
| content ported | 2 |
| another lane | 2 |
| gap, closed here | 11 |
| gap, closed in a follow-up | 0 |
| gap, open | 0 |

Counts are lane 2's distinct recorded inputs per test (test-audit/lane-2-provenance/lane-1-files.md).

### Evidence codes (each read)

- MECH: lane 2's `package_mechanic_runs` (`sylvia-app/tests/package_mechanic_runs.rs`, `every_recorded_package_mechanic_context_runs_as_python`, over `crates/sylvia-app/tests/vectors/package_mechanic_runs.json.gz`; 5,760 contexts, test-edited runtimes kept as line patches of the shipped runtime): every MechanicContext the test's actions gave the packaged mechanic, the whole outcome (result, mutations, consequences, choice, card, label) compared. SPATIAL, EXEC, SURF, PLAYER, VALID, DIRECT: lane 2's other recordings (README).
- ACT: `sylvia-app/tests/action_execution.rs` (every step of Python's execute_action on Riichi, receipts or refusals with MechanicsRejected details, final database row for row) and `sylvia-store/tests/actions.rs` (each operation on a reopened store, database dumps): commit, refusal writes nothing, exact replay returns the same receipt, a fresh owner replays the durable key.
- CHOICE: `choice_resolution.rs` (execute_action and resolve_mechanics_choice on the F3 clockwork package, one- and two-choice campaigns), `player_choice.rs`.
- SNAP: `snapshots.rs` (snapshot, model_context_snapshot and display reads on eight Python-made profiles).
- BOUND: `decision_boundary_vectors.rs` (package_model_decision_boundary, signal-static among them).
- CAT: `catalog_tool_vectors.rs` (catalog-facing tool helpers), `content_reads.rs` (catalog with/without unexposed, GM guide, on four profiles).
- PANEL: `campaign_panels.rs`, `audit_campaign_panels.rs`, `panel_action.rs`, `card_action.rs`.
- DIAG: `sylvia-store/tests/mechanics_diagnostics.rs` (safe mechanics diagnostics and Full Audit status).
- LIST: lane 4's `sylvia-agent/tests/listing_vectors.rs` (MCP tool listing on srd-mechanics-turn, byte for byte) and `tool_projection_vectors.rs` (every SRD Lite tool's model schema).
- RUNTIME: `package_runtime_vectors.rs` (validate_package_runtime on the signal-static fixture and mutations).
- SESSION <name>: a comparison session (Python recording replayed by the Rust owner).
- CONTENT: the test only reads the shipped package files (guide wording, tool descriptions, metadata) and asserts them; no port code runs. Policy (as the manager's (b) for frontend pins, and gap AK): a pin that guards a product decision or safety property is ported to a Rust content guard (`sylvia-app/tests/audit_srd_content.rs`); others n/a.

### test_alpha_04_ruleset_neutral_package.py (11)

| Group | Class | Evidence |
| --- | --- | --- |
| The model never supplies engine-bound fields: d20_test hides actor_state, ability, proficiency_factor and derives them; creature attack binds actor; player attack binds actor_state; movement binds the actor and needs distance >= 0.5 (4) | C + CONTENT (port) | Projection: LIST (d20_test and every SRD tool's model schema, byte for byte; 58 d20_test listings). The record's own schema facts are CONTENT guarding the engine-owned binding decision: port. |
| GM guide and tool descriptions: d20 only when uncertain, no invented competence; declared hostility starts combat, no prose de-escalation; model_behavior metadata (2, part of 1) | CONTENT (port) | Product decisions on GM behaviour. |
| A light attack offers a follow-up only with a different carried light weapon (2) | C | MECH 2, SPATIAL 14. |
| A non-choice model argument is bound from authoritative state (1) | C | MECH 1. |
| Runtime admission: an unknown or cyclic static call is refused (2) | C | RUNTIME: "Package runtime static call cycle includes 'commit_program'", "...references unknown tool 'nowhere'". |
| Runtime admission: a numeric bound present on one side only does not match (2) | GAP P1 (closed) | No case with only a min/max differing found; add the test's two edits to the package-runtime generator. |
| Format-3 neutral package: installs, catalog and boundary, panel actions, MCP list, a validation refusal with its safe diagnostic and no revision, commit, reopen by another owner, exact replays, definition context (1) | C (composed) | MECH 3 (the three actions' contexts and outcomes); BOUND and CAT (signal-static); DIAG; ACT (replay, reopen); PANEL (actions projection). The neutral-handler assertion on the fixture runtime is test-fixture content (n/a). |
| A package precondition refusal reaches the GM as its exact message with no state change (1) | C | MECH 1 (`ruleset_precondition_failed` with the message); ACT (refusal writes nothing). |

### test_combat_inventory_guard.py (2)

| Group | Class | Evidence |
| --- | --- | --- |
| An uncarried weapon is refused (primary, Extra Attack, light follow-up) with the action budget and damage unchanged, then a carried one commits; both survive a reopen (2, 3 cases) | C | MECH 16 (refusals and commits, outcomes compared), SPATIAL 24; ACT (refusal writes nothing; reopen). |

### test_gm_memory_casting_hotfix.py (26)

| Group | Class | Evidence |
| --- | --- | --- |
| Recipient preflight keeps engine and caller ownership; every implemented spell and root keeps its recipient invariant; non-creature routes; all top-level refusals before effects (4) | C | EXEC 96, 702, 4, 1. |
| Recipient-contract derivation from runtime bindings, call time and family normalization (2) | NA | `scripts/srd_lite_recipient_contract` is build tooling; the port reads the built runtime. |
| Casts through the real roots: staged caller-selected recipients refuse before spending; baseline-accepted casts in both packages; staged combat range owned by saved geometry; group recipients need no scalar range; named failures give a safe refusal or valid no-op; somatic component refused; range refusals name scene inputs; a cast at a character without saved statistics is refused with a reason (8) | C | MECH (every context kept, the baseline casts' test-edited runtimes as line patches of the shipped runtime); SPATIAL; ACT (no state change). |
| The advertised healing flow and the other-creature touch refusal correct once and then commit the exact effects (2) | C (engine) / lane 4 (the correction) | MECH 2 + 2; the model's one correction is the provider session's. |
| Missing derivation source names the input; spell display names and exact participant fill keep authorization (2) | C (lane 4) | `sylvia-agent/tests/tool_batch_vectors.rs` arguments cases (`mechanics_derivation_source_missing`; "spell by name", "spell with dashes", "caster from its state", "caster already given", "caster state unknown"). |
| Permanent refusal = a first unconditional literal-false require only (1) | C part / GAP P2 (closed) | CAT "permanently refused" (first require false, with a tail); `audit_rules_update` retire-conditional, retire-later. Not reached: the bare stub and the nested `if`: add to the catalog-tool generator. |
| The GM's provider catalog on a Lite save excludes permanent refusals and keeps the lock (95 tools, under 290 kB, contingency fact hidden but kept by authority) (2) | lane 4 (with LIST) | The provider tool list; LIST compares the SRD session's listing byte for byte. |
| A retained Alpha4 (0.3.15) catalog filters stubs without upgrading the saved pin (1) | C (owner) / lane 4 (provider catalog) | The saved pin: `audit_rules_update` `published-alpha4` (the Alpha4 save keeps its lock until the update is adopted). The GM's provider tool list on it is lane 4's. |
| Out-of-roster spell refusal tells the GM what it can cast; schema-minimal provider-only tools explain themselves (2) | C (lane 4) / lane 4 | `tool_batch_vectors` `spell_unavailable` with allowed values; the provider-only tools' feedback is the provider session's. |
| Saved memory reaches the provider after a reopen without history answers; the real transport restores act progress and secret audiences (2) | lane 4 / lane 3 | Provider transport and session memory. |

### test_launch_lite_safety.py (4)

| Group | Class | Evidence |
| --- | --- | --- |
| The archived Full ruleset (`wotc.srd.5.2.1`) cannot materialize a mechanic while other rulesets still do (1) | C | `package_mechanic_vectors.json` ("Full is archived"). |
| A stale Full library record is kept but absent from launch discovery, and the Interview refuses it (1) | C (Interview) / GAP P4 (closed) | Interview: `interview_content_vectors` ("Full is archived"). Discovery: `sylvia-owner/src/creation_catalog.rs` filters it, but no creation-catalog vector has an archived-Full candidate (lane 5's crate; tell lane 5). |
| The 20,000-operation budget and 32-deep calls are shared across nested calls; an overrun rolls back and reopens (1) | C | MECH 2 (the probe and the overrun's outcome); ACT (rollback). |
| The exact 117-spell roster; out-of-Lite spells refused with state preserved (1) | C / NA | MECH 4 (the refusals); the roster's build script is tooling (NA). |

### test_lite_panel_combat.py (3)

| Group | Class | Evidence |
| --- | --- | --- |
| Lite panel controls: a spell control spends once and reopens; melee, ranged, Dash and end turn stay distinct; stale, unauthorized and out-of-range controls mutate nothing (3) | C | MECH 35, PLAYER 23, SPATIAL 43, SURF 55; PANEL `panel_action.rs` (player_action steps, stale revisions); ACT (reopen). |

### test_lite_player_encounter_boundary.py (2)

| Group | Class | Evidence |
| --- | --- | --- |
| The withdrawn player End-encounter control is dropped for Lite at any pinned version, other rulesets' controls untouched (1, 2 cases) | C | `launch_compatibility_vectors` ("lite primary", "lite with a dependency", "lite only as a dependency" with the End action). |
| Ending the encounter is GM-only; the player's refusal keeps damage and resources (1) | C | MECH 6, PLAYER 2, SPATIAL 11, SURF 10; BOUND. |

### test_lite_public_first_aid.py (3)

| Group | Class | Evidence |
| --- | --- | --- |
| Admitted Lite exposes ordinary first aid (`stabilize_srd_creature`) in its catalog (1) | C | SESSION srd-mechanics-turn (the Lite catalog the GM receives). |
| A native check keeps hp, conditions and cost and reopens exactly; an invalid first aid is atomic (2) | C | MECH 17, SPATIAL 9; ACT. |

### test_monster_pending_transition.py (1)

| Group | Class | Evidence |
| --- | --- | --- |
| A monster's automatic finish waits for its pending attack and survives a reopen (1) | C | MECH 8, SPATIAL 17; ACT. |

### test_native_followups.py (4)

| Group | Class | Evidence |
| --- | --- | --- |
| Darkvision, Sleep shake, Speak with Animals and Alter Self follow-ups act on the actual saved source (4) | C | MECH 14 (every context kept, outcomes included), SPATIAL 9. The execution recording's one skip per test is the test's own observer around `execute_tool` re-reporting those same mechanic calls, not a missing context (lane 2). |

### test_native_monk_advancement_contract.py (2)

| Group | Class | Evidence |
| --- | --- | --- |
| Monk confirmation uses the computed speed and keeps base speed; a wrong resulting speed is refused unchanged (2) | C | MECH 12; ACT. |

### test_nested_runtime_bindings.py (2)

| Group | Class | Evidence |
| --- | --- | --- |
| Nested arguments and public state bindings commit their exact contexts (with `export_context`); a public mechanic overrides supplied state values (2) | C | MECH 9; ACT. |

### test_retained_117.py (1)

| Group | Class | Evidence |
| --- | --- | --- |
| A retained spell cast's receipt, slot, retry and reopen (1) | C | MECH 21, SPATIAL 1; ACT (exact retry, reopen). |

### test_riichi_mahjong.py (9)

| Group | Class | Evidence |
| --- | --- | --- |
| A normal start deals four seats, red fives and a private wall; discard/response turns keep tiles and refuse a stale choice; seat views hide other hands and the client cannot pick a viewer; action tokens leak no hand order or private count (4) | C | MECH 9, SURF 10; SNAP (`model_context_snapshot` hides engine-private state on the two Riichi campaigns); PANEL (`campaign_panels.rs`). |
| The opponent context and an ordinary reference expose only permitted information (1) | C | MECH 2; BOUND; SNAP (Riichi decision scope projection). |
| A resumed GM seat must take a real action (only `select_actor_action`, tool choice required) before campaign narration (1) | C (engine) / lane 4 | MECH 3; the provider request shape is lane 4's (`sylvia-agent/tests/actor_decision_vectors.rs`). |
| A real match reopens without reshuffle or action replay; a complete match from the normal start through one extension (2) | C | MECH 88, SURF 2; ACT (reopen; replay by durable key). |
| The original Riichi Club Setting is an ordinary campaign choice and a player character can be created for it (1) | C | `sylvia-owner/tests/creation_catalog` vectors (`pneuma.riichi-club` among compatible Settings, 84 occurrences); `party_vectors` riichi-quick-test (a Riichi player materialized). |

### test_riichi_progression.py (25), test_riichi_scoring.py (11)

| Group | Class | Evidence |
| --- | --- | --- |
| Every progression rule (multi-ron payment and sticks, call priority, kans and the dead wall, furiten, match end and extension, draws, red fives, riichi deposit, robbing kans, pao, aborts, nagashi, chi swap limits, no illegal post-call discard) (25) | C | MECH 215 (each test's contexts and outcomes). |
| Every scoring rule (pinfu, open tanyao, fu for pairs, sets and waits, seven pairs, yakuman waits and stacking, no round-up to mangan, highest-scoring reading) (11) | C | MECH 28. |

### test_runtime_choice_sequences.py (1)

| Group | Class | Evidence |
| --- | --- | --- |
| Two choices: each awaiting receipt, no state change while pending, retries return the same receipt, commit once (1, part) | C | MECH 6; CHOICE (two-choice campaign: execute, resolve, retries). |
| The pending second choice survives export and recovery (portable and repeated), then resolves to the same receipt and commits once; later retries return the final receipt (1, part) | GAP P5 (closed) | No export/recovery run holds a pending choice sequence (choice runs have no export; lane 3's capture and recovery runs have no awaiting choice). Lane 3's subject (export/recovery) on lane 1's clockwork package: close with lane 3. |

### test_saved_weapon_sets.py (37)

| Group | Class | Evidence |
| --- | --- | --- |
| Saved weapon sets: preparing, switching, pairs, quantities and serials, shields, two-handed and thrown weapons, ammunition, reactions, inventory loss and forced drops, Shillelagh on identical copies, hands and grips (37) | C | MECH 113, SPATIAL 83; each test's refusals compared with no mutation. |

### test_side_decision_scope.py (4)

| Group | Class | Evidence |
| --- | --- | --- |
| The runtime admits the new side scope and keeps the legacy boundary form (1) | C | VALID 2; BOUND. |
| The GM control message lists the complete eligible actor set with their state (1) | C (lane 4) | `actor_decision_vectors` / `round_vectors` (`active_side_id`, `eligible_actors`). |
| An installed side scope interleaves resources, refreshes tools, refuses stale input and reopens (1) | C | MECH 4; ACT (StaleRevision, reopen); BOUND. |
| A player side scope is projected without changing package resources (1) | C | `decision_scope_vectors` (player-owned scope, eligible actors with state). |

### test_srd_acrobatic_movement.py (2), test_srd_attack_budget.py (5), test_srd_attack_conditions.py (7), test_srd_condition_spells.py (6)

| Group | Class | Evidence |
| --- | --- | --- |
| Acrobatic surface movement spends only its cost and needs the earned feature (2); Extra Attack, multiclass attack counts, Action Surge with movement, Nick once per turn, Multiattack components (5); attack conditions: incapacitated, Dodge, exhaustion in the total and card, reach and range, long range and unseen, Shield of Faith AC, a critical on an unconscious character (7); condition spells: actions disabled, saves release their own target, target type and range, immunity, independent sources, free-time expiry and idempotent retry, self-incapacitation ends concentration (6) | C | MECH and SPATIAL counts per test (lane-1-files.md); every refusal's outcome compared; ACT for the retry. |

### test_srd_action_budget.py (6)

| Group | Class | Evidence |
| --- | --- | --- |
| Action Surge: one extra action, never pays for magic, no effect when ineligible, discarded at a new turn, not consumable by a generic spend (5) | C | MECH per test. |
| A committed surge's exact retry after an owner reopen spends nothing again (1) | C | MECH 1; ACT (fresh owner replays the durable key). |

### test_srd_advancement.py (15)

| Group | Class | Evidence |
| --- | --- | --- |
| Profile writes refresh named references and keep captured before-values (1) | C | EXEC 1. |
| Awards, confirmations, level choices, retroactive Constitution, adapted characters, the level-5 bonus in the next check, invalid builds, XP without an unearned level, multiclass hit dice, cancel, duplicates (11) | C | MECH 45; CHOICE (the GM waits for the level choice); ACT (replay, reopen). |
| A levelled campaign exports and recovers at its new level (1, part) | C (composed) | Export and recovery carry state and participants generically (lane 3's `capture_runs`, `recovery_runs`); the level-up itself MECH. |
| An advancement policy needs a complete declared method: empty, missing milestones or XP sources, a bad range are refused (1, 5 cases) | GAP P6 (closed) | `plan_state_vectors` mutates starting mechanics at random; add these four faults explicitly. |
| Plan admission enforces the retained required policy (`plan_required_state_invalid`) and admits the complete one (1) | GAP P7 (closed) | No vector holds `plan_required_state_invalid`; add to the plan-admission generator. |
| Live profile replacements refuse foreign owners and an invalid schema (1) | C | `participant_mutations.rs` (`mechanic_mutations_are_owned`, refusals compared). |

### test_srd_composite_damage_contract.py (1)

| Group | Class | Evidence |
| --- | --- | --- |
| A public Flame Strike packet survives refusal, retry and reopen (1) | C | MECH 2; ACT. |

### test_srd_creature_preparation.py (6)

| Group | Class | Evidence |
| --- | --- | --- |
| Preparation keeps declared stats, refuses duplicates and players, creates nothing when invalid, retries return the receipt, keeps Multiattack and refuses invalid component lists; an agreed end closes the turn and allows the next opponent (5) | C | MECH 11; ACT (exact retry). |
| Preparation cannot add or reset entities during combat (1) | C (composed) | Refused before the mechanic runs (no context recorded): the tool's state predicate makes it unavailable in combat; ACT ("Package tool is inactive or unavailable", nothing written). |

### Creature space: test_srd_creature_space_detours.py (2), _elevation_routes.py (8), _first_leg.py (3), _owner.py (6), _passages.py (2), _review.py (5), _terrain_routes.py (5)

| Group | Class | Evidence |
| --- | --- | --- |
| Routes for creature space: detours past hostiles, elevation (3D distance, clearance, ceilings, sealed walls), affordable first legs and repricing, non-stacking difficult terrain, passages, terrain-priced detours; previews equal for hidden changes, execution authoritative; panel preview, confirmation, cancellation, stale refusal, retry and reopen; budget exhausted or destination occupied refuse atomically; prone saved at turn end; exploration keeps its travel boundary (30) | C | MECH 133, PLAYER 82, SPATIAL 2,242, SURF 236; PANEL (`panel_action.rs` confirmation, stale revision); ACT (retry, reopen); BOUND. |
| An ordinary action to an occupied endpoint is unavailable and refused with no mutation (1, parametrized) | C (composed) | Refused at the owner's player check before a mechanic (nothing recorded): PLAYER (occupied endpoints in other creature-space tests' checks), `panel_action.rs` refusals write nothing. |

### Rules files whose every situation runs through packaged mechanics, with generic retry, replay and reopen

| File (tests) | Class | Evidence |
| --- | --- | --- |
| test_srd_disciplined_survivor.py (12) | C | MECH 83 (every context kept, the reopen/retry test's edited runtime as a line patch), SPATIAL 32; CHOICE; ACT. |
| test_srd_equipment.py (35 of 38) | C | MECH 146, SPATIAL 91; ACT (reopen); CHOICE (style confirmations). |
| test_srd_falling.py (9), test_srd_initiative_recovery.py (6), test_srd_lite_combat_window_guarantee.py (1), test_srd_lite_defense_boundaries.py (4), test_srd_lite_defenses.py (12) | C | MECH 34, 28, 2,543, 52, 144; SPATIAL 16, 4,818, 65, 161; ACT; BOUND. |
| test_srd_lite_foundation.py (21 of 23), test_srd_lite_insect_zone.py (1), test_srd_lite_launch_direct.py (2), test_srd_lite_offensive_acquisition_incremental.py (1), test_srd_lite_progression_cantrips_c.py (1), test_srd_lite_ray_reactions.py (5), test_srd_lite_spare_dying_incremental.py (2), test_srd_lite_travel_support.py (2), test_srd_lite_true_strike_progression.py (1), test_srd_lite_utility_support.py (5) | C | MECH 221, 35, 47, 9, 37, 30, 19, 19, 18, 69; SPATIAL as recorded; ACT; CHOICE. |
| test_srd_lite_locked_window_recovery.py (5) | C | MECH 31 (every context kept, the lite-0.3.28 runtime as a line patch), SPATIAL 35; ACT. |
| test_srd_martial_arts.py (23 of 24), test_srd_npc_spell_casting.py (8), test_srd_opportunity_attacks.py (7), test_srd_public_spell_casting.py (7), test_srd_reaction_spells.py (11 of 12), test_srd_reaction_windows.py (6), test_srd_rest_lifecycle.py (6), test_srd_scene_relations.py (6), test_srd_second_wind.py (5), test_srd_self_restoration.py (8) | C | MECH 107, 45, 29, 23, 56, 17, 60, 17, 6, 33; SPATIAL as recorded; ACT; BOUND (reaction windows). |
| test_srd_spell_advancement.py (11), test_srd_spell_grant_uses.py (7), test_srd_spell_grants.py (8 of 9), test_srd_spell_materials.py (11), test_srd_spell_object_content.py (2), test_srd_spell_preparation.py (5), test_srd_spell_secondary_effects.py (4), test_srd_spell_wave3_information.py (11), test_srd_stunning_strike.py (7), test_srd_unarmed_creatures.py (6), test_srd_wholeness_of_body.py (6 of 7) | C | MECH 54, 28, 35, 25, 9, 38, 446, 35, 56, 14, 30; SPATIAL as recorded; ACT; CHOICE. |
| test_srd_superior_defense.py (15) | C | MECH 129 (every context kept), SPATIAL 12; ACT. |
| test_srd_extended_casting.py (1 of 3), test_srd_size_rank_contract.py (3 of 5), test_srd_movement_preview_route.py (3 of 6) | C | MECH 2, 42, 19; PLAYER 3, 22; SPATIAL 4, 37, 527; SURF 12, 57; ACT. |

### Remaining single situations in those files

| File | Group | Class | Evidence |
| --- | --- | --- | --- |
| test_srd_equipment.py | Creation calculates armor class from worn gear (magic bonus, none), requires each earned Fighting Style (levels, Champion, multiclass sources), refuses worn gear not carried (3) | GAP P8 (closed) | `character_state_vectors` materializes the twelve starters and random mutations; these cases are not in it. Add them to its `direct` set. |
| test_srd_martial_arts.py, test_srd_wholeness_of_body.py | Creation derives Focus from Monk level and the Wholeness of Body pool from the feature and Wisdom (2) | GAP P8 (closed) | Same: add to `direct`. |
| test_srd_size_rank_contract.py | An imported Human keeps the selected size rank in saved creature state across a reopen (1, 2 ranks x factories) | GAP P8 (closed) | Campaign initialization of the participant's `size_rank` (`initialize_campaign_character_state`); add the size ranks to `direct`. |
| test_srd_size_rank_contract.py | Budget combat declares Medium creatures without changing physical bodies (1) | NA | Asserts the test's own fixture state (`_combat_case`). |
| test_srd_extended_casting.py | The continued-action metadata copy and the public casting schema match the build scripts' contracts (2) | NA | `scripts/srd_reaction_spells`, `scripts/build_srd_5_2_1_mechanics`: build tooling. |
| test_srd_reaction_spells.py | Reaction profiles refuse changed source constants (1) | NA | Build script (`SystemExit`). |
| test_srd_spell_grants.py | Class tables keep twenty rows and the Warlock cap (1) | NA | `scripts.srd_spell_grants`: build tooling. |
| test_srd_lite_foundation.py | The exact roster against the historical research archive (1) | NA | Build tooling (`build_catalogue`). |
| test_srd_lite_foundation.py | The shipped spell catalogue's version stamp names the shipping Lite version (1) | CONTENT (port) | A release guard on the shipped archive. |
| test_srd_movement_preview_route.py | A preflight path declaration is closed (1) | C | `catalog_tool_vectors` and `package_runtime_vectors` (`preflight_path` declarations through the player-control parse). |
| test_srd_movement_preview_route.py | An invalid or exhausted drawing is refused; the drawing is bounded to its closed public fields (2) | GAP P10 (closed) | `sylvia-app/src/spatial_preview.rs::project_preflight_path` has no direct test; recorded previews hold only valid drawings. Add the tests' routes, invalid costs and changes as direct vectors (tell lane 3: its spatial-preview presentation gap is next to it). |

### test_td_native_panel_repairs.py (4)

| Group | Class | Evidence |
| --- | --- | --- |
| Every declared cost uses the native read-only context and variable prices (1) | C | PLAYER 22, SPATIAL 17. |
| Native character controls: per-action AP prices, an enemy not under control refused, retry and exact reopen; authored low edges qualify shots from both angles (2) | GAP P9 (closed) | Python ran these only through `scripts/qa` in a subprocess, with nothing recorded. Now `sylvia-app/tests/audit_td_native_panels.rs` replays `generate_audit_td_native_panel_runs.py`'s five scenarios on `tests/fixtures/td-native-panels-0.1.6`: the character panel's crouch, stand and reload-retain controls (preview, confirmed execution, exact retry), an enemy selection refused, and the map's fire control at the authored low edges from both sides. Every answer and final database match Python's. |
| The package builder keeps native bodies and uses authored presets (1) | NA | `scripts/qa/build_td_panel_candidate.py`: build tooling. |

### Gap status (rules files)

- CONTENT (ported): `sylvia-app/tests/audit_srd_content.rs` (1b52a08a): d20 only when uncertain and no invented competence; declared hostility starts engine-owned combat (with model_behavior); the engine binds the acting creature; the spell catalogue's version stamp. Pure wording pins n/a.
- P1 closed (652a687a): `package_runtime_vectors` two bound cases, each with its own declaration set ("does not match").
- P2 closed (652a687a): `catalog_tool_vectors` bare stub (refused), conditional, later and nested (not).
- P4 closed (d1c48fdf, lane 5's vectors, lane 5 agreed): `creation_catalog_vectors` archived-Full candidate kept but absent, ordinary candidate listed.
- P5 closed (1ccb07e0): `audit_choice_export.rs`, both variants, Rust's own export and recovery, final database row for row.
- P6 closed (b4105ca5): `plan_state_vectors` five policies through validate_plan_state.
- P7 closed (b4105ca5): `audit_plan_required_state.rs` (`plan_required_state_invalid`, then admitted and replayed; database compared).
- P8 closed (297863a2): `character_state_vectors` `direct` gains 16 creation-time cases.
- P10 closed (209a97e2): `audit_preflight_path.rs` 12 cases.
- P9 closed: `audit_td_native_panels.rs`, five scenarios on the TD native panel fixture, answers and final databases row for row.
- Retained Alpha4 (0.3.15) catalog: the pin covered by gap U's published scenarios; the provider catalog lane 4's.
- Lane 4's subjects: sent to lane 4 with the exact test names.
- Skipped contexts: none left. Lane 2's package_mechanic_runs (5,760 cases) keeps every context, test-edited runtimes over 2 MiB as line patches of the shipped runtime, all replayed identically in Rust; test_native_followups' execution skips are a duplicate view of kept mechanic calls.
