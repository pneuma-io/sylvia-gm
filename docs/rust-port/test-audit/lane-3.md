# Lane 3 test audit: storage and authority

The Python tests on lane 3's list (`test-audit/lane-3.txt`), each grouped by the situation it
checks and classified against the Rust port on `main`:

- **covered**: a named Rust test, vector or comparison session checks the same situation, and was
  read to confirm it;
- **n/a**: the situation cannot arise in the Rust build, with the reason;
- **gap**: nothing checked it. Each gap found here was closed by a new check (vectors made from
  Python's own test inputs, or a Rust test against Python's recorded answers), or is named below as
  still open. Covered without evidence counts as a gap.

A group the Rust code of another lane decides is marked with that lane and was sent to it (copying
the manager). Files moved to other lanes are listed at the end. The five files lane 1 passed on
(`test_alpha_f2_event_protocol`, `test_alpha_f3_package_activation`,
`test_alpha_f3_package_publication`, `test_alpha_f5_smoke`, `test_private_session_reopen`) and the
ten owner-side `test_alpha_f6c_canonical_frontend` tests are audited here too.

## Totals

| Files | Groups | Covered | n/a | Sent to another lane | Gaps found | Gaps closed | Gaps open |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 40 | 218 | 125 | 15 | 5 | 73 | 69 | 4 |

A group with a covered part and a gap counts once, as a gap. Mixed rows name each part.

## Gaps still open

| File | Group | State |
| --- | --- | --- |
| test_result_card_actions.py | A panel's and a saved card's confirmation name the controlled actor (1) | covered (panel) / GAP (card) |
| test_result_card_actions.py | An old card is checked against the tool's current schema, unavailable and refused, its display unchanged (1) | GAP |
| test_spatial_preview.py | Availability returns a player-known map preview: hidden obstacles change the committed route but not the preview; blocked and unaffordable moves keep honest estimates; a firing preview uses the authored origin and partial exposure (3) | lane 2 (the preview) / GAP (the owner's presentation) |
| test_fc_campaign_journey.py, test_fc_campaign_progress.py, test_fc_party_combat.py | A release journey through the desktop's Interview and Builder commands: a sparring debt admits its opponent and starts combat (journey); a two-act campaign completes and keeps the player's ending choice (progress); a built party shares Initiative, attacks, recovery and a saved ending (party combat) (3) | gap, closed (to the encounter) / GAP (named limit: turn-by-turn combat) |

The release journeys run as comparison sessions up to each encounter; turn-by-turn combat is the
named limit, since initiative follows random action identities. The two card cases and the map preview's presentation need
a player control scope on a saved card, a rules update that changes a saved card's tool schema, and
a tactical map with a non-empty availability presentation; none of the current bases has them.

## Checks added by this audit

- Fault seam `Faults::before_migration_commit` (`sylvia-store`, stages `reasoning` and `effort`) and
  `AuthorityStore::open_for_application_owner_with_faults`, for startup migration faults;
  `builder_sources::replace` with a unit-test-only `replace_fault` (Python's `os.replace` patch).
- New vectors: `reference_text_vectors.json`, `continuity_migration.json`, `interview_upgrade/`,
  `export_capture/lifecycle.sqlite3.gz`, `purge/purged.sqlite3.gz`.
- Extended vectors: package staging tampers, stored-authority tampers and the lock swap, private
  records decode cases, archive provenance and prior-format archives (and the recovery runs over
  them), panel booleans, the Interview `target_identity`, purges during work and across a recovered
  generation, Python's rule-less sentences.
- Part 2 (`test_player_action_availability.py`, `test_safe_file_adapter.py`): seventeen panel-action
  scenarios built on the availability tests' own setups, a run's `holding_session`, and test-only
  seams `safe_file::publication_fault`, `backup::backup_fault` (temporary names, verification, the
  cleanup swap) and `safe_file::linux::sync_fault`, with `publication_fault_tests` (Linux cases in
  its `linux` module).
- New Rust tests: `migration_faults.rs`, `campaign_isolation.rs`, `continuity_migration.rs`,
  `interview_upgrade.rs` (store), `action_concurrency.rs`, `reference_text_vectors.rs` (app),
  `startup_order.rs` (owner), and unit tests for the export preflight, private-records bounds,
  Builder-source publication faults, Markdown sections and the Campaign Plan file.

## Per file

## test_alpha_f6h_builder_source_ingestion.py (11 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Text and text-layer PDF ingested under opaque identities; host paths and names never in the projection; the same batch again is a replay (`created` false) (1) | covered | `sylvia-store/tests/builder_source_ingest.rs` over `builder_source_runs.json`: cases "every text type", "PDF and text together", "replay"; each answer's projection and the whole workspace tree are compared exactly with Python's, so no path or name can appear that Python's lacks. |
| Unsupported type, invalid UTF-8 and a PDF with no text layer refused, leaving no source tree (3) | covered | Same run: "unsupported type", "not UTF-8", "PDF with no text layer" (refusal class, code, message and the empty tree). |
| More than eight files, and duplicate content, refused (1) | covered | Same run: "nine files", "duplicate content". |
| The byte and extracted-character limits refuse, leaving nothing (2) | covered | Same run: "byte limit" (a 32 MiB + 1 file) and "character limit" (two 1.1M-character files), at the real limits Python's test lowers by patching. |
| An encrypted PDF refused (1) | covered | Same run: "PDF with an empty user password", "PDF with a real user password". |
| PDF decompression past the limit refused as the parsing limits (1) | covered | Same run: "PDF inflating past the limit" (parsing limits), plus the on-a-page-without-resources and unused variants. |
| A permanent purge removes only the Builder source subtree (1) | covered | `sylvia-owner` `commands::campaigns` replays `sylvia-app/tests/vectors/purge/purge_runs.json` (Python's `handle_purge_campaign`): the workspace tree after every operation, with other files kept. |
| A purge quarantine is restored or finished at the next launch (1) | covered | `sylvia-owner/tests/purge_reconcile.rs` over `reconcile_runs.json`: states `committed` (journal and sources deleted) and `live` (sources restored), plus `wrong_campaign`, `no_receipt_not_live`, `nothing_pending`. |
| A failed batch publish answers "workspace is unavailable" and leaves no partial private files (1) | gap, closed | `sylvia-store` unit test `builder_sources::tests::a_failed_batch_publish_leaves_no_partial_private_files`: the Builder source modules' one `replace` (their `os.replace`) fails in test builds through `replace_fault`, as Python's patch does; "Builder source workspace is unavailable" and no `.txt` left. |
| A failed purge-journal publication answers "could not be quarantined" and keeps the sources; an abandoned temporary journal is removed at launch (1) | gap, closed (journal) / covered (abandoned) | Journal: `builder_sources::tests::a_failed_purge_journal_publication_keeps_the_sources` (publications to `purge-*` fail: "Builder source workspace could not be quarantined", the source kept, then an abandoned temporary journal removed by `reconcile_builder_source_purges`). Abandoned: `reconcile_runs.json` state `abandoned_temporary`. |
| `pypdf==6.15.0` is a pinned production dependency (1) | n/a | Python packaging. Rust's equivalent pin is `pdf-extract = "=0.12.1"` / `lopdf = "=0.42.0"` in the workspace `Cargo.toml` (#549). |

## test_campaign_export_sizing.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The preflight's record size equals the canonical record's bytes, escapes, Unicode and control characters included (1, 9 cases) | covered | `sylvia-store::campaign_archive::canonical_authority_record_size` is the canonical record's own length, so the equality cannot fail; the record bytes are `pyjson`'s canonical dump, proven against Python's escaping by `sylvia-base/tests/pyjson_vectors.rs`, and whole archives by `sylvia-store/tests/export_writer.rs` (published archive bytes exact). |
| Many small operations beside one large construction pass the preflight (1) | gap, closed | `sylvia-store` unit test `export::tests::the_preflight_sizes_rows_and_totals_as_python_does`, "many small": 75 operations, one of 160,000 characters, pass as in Python. |
| The preflight still refuses an over-limit value, row and total (1, 4 cases) | covered (value) / gap, closed (row, total) | Same unit test at the real limits (Python's test lowers them), each answer recorded from Python's `_preflight_export_relations` on the same rows: a value at 16 MiB (row limit), over it (value limit), two 9 MiB values (row), 3 MiB of `\x01` (row, by escaping), 7 x 10 MiB (total) and 6 x 10 MiB (passes). Value also in `capture_runs.json`. |

## test_canonical_json_reuse.py (6 tests)

Python keeps a bounded cache of decoded canonical JSON (`_CanonicalJsonReuse`) behind `_parse_canonical_json`. Rust has no such cache: `sylvia-store::actions::load_json` decodes every stored value fresh, so what these tests guard (a reused value is never wrong, stale, shared or unbounded) cannot arise.

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A scripted GM session saves and reads exactly the same with and without reuse (1) | n/a | Tests the cache against no cache; Rust has only the no-cache path. What a scripted session saves and reads is checked against Python by the comparison sessions (`ruleless-turn`, `srd-mechanics-turn`, `reopen` and the rest). |
| Identical input returns the same deeply frozen value (1) | n/a | Cache identity and Python's frozen containers; Rust returns an owned value per read. |
| A refused input is refused every time, then a good one reads (1, 6 cases) | covered (the refusals) / n/a (the caching) | The decode's refusals are proven against Python: duplicate members, `NaN` and non-JSON by `sylvia-base/tests/json_hooked_vectors.rs`; a stored row that is not the exact canonical text by `campaign_file_runs.json` ("exact canonical representation"); an overflow to a non-finite number by the hooked vectors' non-finite flag, which `load_json` refuses as Python's `TypeError`. |
| Different inputs never share a result (1, 5 cases) | n/a | No cache to share; each decode is the same proven decode. |
| The cache keeps its bound, least recently used first (1) | n/a | No cache. |
| Concurrent decodes return the fresh value (1) | n/a | No cache. |

## test_display_campaign_reads.py (1 test)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The display snapshot keeps current state, lock, participants and revision without history (1, part) | covered | `sylvia-app/tests/snapshots.rs` over `snapshot_runs.json`: every campaign of eight Python-made profiles read with `snapshot` and six display queries, each compared with Python's. Rust's display reads use `display_snapshot` (`campaign_panels.rs`, `player_projection_page`). |
| A projection page after a sequence equals the complete projection's tail; past the end and without a sequence it is empty (1, part) | covered | `sylvia-app/tests/player_projection.rs` (`card` scenario: `projection`, then `page` at several sequences, before and after narration). |
| Panels name the response action and its shot effects; a card's control check is available (1, part) | covered | `sylvia-app/tests/campaign_panels.rs` (panels' `response_action` and `shot_effects`); the card's availability by `sylvia-app/tests/card_action.rs` ("the card's checks", #569). |

## test_draft_lifecycle_schema.py (1 test)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Schema 10 keeps v9 operation rows and relaxes only the draft-lifecycle basis (unbound renames allowed, a partial or unbound confirmation refused) (1) | covered | `sylvia-store/tests/schema_vectors.rs` proves `MIGRATION_10_SQL` byte-identical to Python's and the bundled SQLite the reference one, so the same constraints refuse the same rows; `sylvia-store/tests/python_fixtures.rs` opens Python-made databases at each schema state and reaches Python's migrated states. |

## test_fresh_profile_schema.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A new profile finishes its migrations once, with one verified pre-migration backup that reopens (1) | covered | `sylvia-store/tests/python_fixtures.rs` `a_fresh_folder_reaches_the_python_fresh_state`: `open_for_application_owner` on a new folder then `prepare_new_campaign_storage`, compared with Python's fresh state (schema digests, migrations, extension rows and the pre-migration copy). |
| An existing profile keeps its schema and packages (1) | covered | `python_fixtures.rs`: every Python-made schema state (v3 to v12) opened (`open`) stays at Python's state until a campaign operation advances it (`campaign`). |
| A pre-migration backup that fails leaves the profile at its version, retryable (1) | gap, closed | `sylvia-store/tests/migration_faults.rs` `a_fresh_backup_failure_leaves_a_retryable_predecessor`, with a real refusal (a file where `migration-sources` belongs): the profile unchanged at schema 3, still new, and the retry reaches Python's fresh state (`schema_fixtures.json`). |
| Owner startup prepares the fresh schema before the bundled preinstalls (1) | gap, closed | `sylvia-owner/tests/startup_order.rs`: the built owner launched on a fresh profile leaves a pre-migration schema-3 copy with no package candidate and a schema-12 profile with both bundles, so the migration ran first. |
| A fresh migration that fails rolls back to the predecessor and can retry (1) | gap, closed | `migration_faults.rs` `a_fresh_migration_that_fails_rolls_back_and_can_retry`: the new fault seam `Faults::before_migration_commit` fails at `effort` in `ensure_campaign_schema` (Python fails `_apply_effort_migration` after its writes); the state is unchanged and the retry reaches Python's fresh state. |

## test_interrupted_package_staging.py (2 tests, 5 cases)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Staging interrupted after 0 or 1 chunks reopens, publishes nothing partial and retries to a published candidate (1, 2 cases) | covered | `sylvia-store/tests/packages.rs` over `package_runs.json`: `retry_and_fault` (chunks deleted mid-staging, reopen, staging read, restage, a publish fault, then the publish) and `damaged_staging_tail` (reopen with a missing tail), databases compared with Python's. |
| Tampered staging is refused at reopen: a chunk's bytes, an oversized prefix, a premature `published` status (1, 3 cases) | gap, closed | `package_runs.json` runs `damaged_staging_chunk_bytes`, `damaged_staging_oversized_chunk` (a `PACKAGE_CHUNK_LIMIT + 1` chunk with its hash) and `damaged_staging_premature_publication`: each `SchemaIdentityError` at reopen, as in Python (`packages.rs`). |

## test_interview_schema_upgrade.py (1 test)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A v9 campaign with an Interview and an independent Builder chat upgrades at startup with its snapshot and session contexts unchanged, a pre-migration copy kept (1) | gap, closed | `sylvia-store/tests/interview_upgrade.rs` over `generate_interview_upgrade_vectors.py`: Python's test fixture made with its own helpers and its own v9 reconstruction; the Rust owner upgrades the same bytes to Python's upgraded database (schema and every row), the pre-migration v9 copy kept. |

## test_package_inspector_runtime.py (1 test)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The bundled SRD Lite candidate's inspection is the complete projection (1) | gap, closed | The `srd-lite-inspection` comparison session: the bundled SRD Lite candidate's complete inspection on a fresh profile, Rust the same as Python on Windows and Linux. |

## test_interview_navigation.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A participants answer with a `target_identity` is saved whole and reads back after a restart (1) | gap, closed | `interview_navigation_runs.json` scenario `target_identity` (Python's exact answer): the answer and the final database row for row (`interview_navigation.rs`). |
| Back, then a Builder launch, keeps every answer and the saved place across restarts; back and forward again (1) | covered | `sylvia-app/tests/interview_navigation.rs` over `interview_navigation_runs.json`, scenario `navigation` (back to `name` and `plan`, the Plan launch, back to `name` and forward to `participants`), each answer and the final database compared with Python's. |
| The exact retry, a conflicting retry, a stale request, forward and unknown steps, and a stale launch write nothing (1) | covered | Same scenario: the exact and conflicting retries, the stale request, forward and unknown steps, the stale launch. |
| Navigation and a Builder subflow through the owner's commands (1) | covered | Comparison sessions `library-commands` (`navigate_guided_campaign_draft`) and `creation-subflows` (`start_guided_creation_subflow`). |
| A changed answer blocks navigation to the answers it detached (1) | covered | Scenario `changed`: back to `ruleset`, a changed Ruleset, navigation to the detached answers refused, then to the re-asked `setting`. |

## test_player_preflight_refusal.py (3 tests, 6 cases)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A nested preflight refusal answers the package's reason everywhere (no receipt, unavailable, the execute refused), writes nothing, and the exact legal retry commits once (1) | covered | The reason: `sylvia-app/tests/player_action_check_vectors.rs` (nested preflight refusals, "enough movement remaining"). The owner's atomic refusal and retry: `sylvia-app/tests/panel_action.rs` (refused moves leave the database as Python's; the move's replay), with #569's receipt and availability steps. |
| An unexpected preflight fault (an effect, an expression, an exception) is the generic reason and never commits (1, 3 cases) | covered | `player_action_check_vectors.rs`: 22 cases answer "This action's availability could not be determined" (preflight failures and faults); `package_mechanic.rs` maps any other failure to it. |
| A boolean in an integer selection is refused before the preflight (1, 2 cases) | gap, closed | `panel_action_runs.json` `plain`: `true` and `false` in the destination, as availability checks, moves and receipts ("Panel action selection is invalid"; `panel_action.rs`). |

## test_portable_identity.py (3 tests, 6 cases)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| An installed and a portable owner on different databases run at the same time (1) | gap, closed | `migration_faults.rs` `owners_of_two_databases_run_at_the_same_time`. |
| The portable build's identity matches its source and executables; a stale one is refused (2, 5 cases) | n/a | `scripts/qa/portable_identity.py`, release QA tooling the Rust build does not ship. |

## test_private_provider_records.py (5 tests, 8 cases)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Inspection is explicit, ordered, per model, and survives a reopen, for a GM session and a Builder chat (1, 4 cases) | covered | `sylvia-app/tests/turn_reads.rs` private-record script (`turn_read_runs.json`): thinking chunks out of order, `inspection_index` (completed, interrupted, a Builder chat, a missing session), `read_thinking`, `provider_continuation` (found, missing, another model, ambiguous); each write on its own store connection. |
| A replay, a conflict and the terminal boundary never overwrite (1) | covered | Same script: the exact replay, the conflicting replay (`IdempotencyConflict`), the refusal after `finish_attempt`, a missing session. |
| An opaque-only response has no thinking entry; deleting the session cascades (1) | covered | The index is compared exactly with Python's after continuation-only records; the cascade is the migration's `ON DELETE CASCADE`, byte-identical to Python's (`sylvia-store/tests/schema_vectors.rs`). |
| The owner's history and index never show the thought; a full backup keeps the records (1) | covered (history) / gap, closed (backup) | History: the session page and context reads compared exactly with Python's (`session_pages.rs`), and the owner's `inspect_provider_thinking` (#544). Backup: `backup.rs` `a_backup_holds_every_row_of_a_played_profile` compares every row of the copy, `provider_private_records` included. |
| The exact schema-10 upgrade, and its rollback when interrupted before commit (1, 2 cases) | covered (upgrade) / gap, closed (rollback) | Upgrade: `python_fixtures.rs` (`v10`). Rollback: `migration_faults.rs` on the Python-made `v10` fixture, interrupted at `reasoning` (Python's `_before_reasoning_migration_commit`): `SchemaIdentityError` "Authority stored integrity could not be verified", the database back at Python's recorded `made` state, and the retry at Python's `open` state. |

## test_reference_text.py (5 tests, 11 cases)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Unicode continuation pages rebuild the source without splitting a character (1) | covered | `sylvia-app/src/reference_text.rs` unit test `excerpts_count_characters_and_drop_a_cut_character`; continuation against Python through `read_campaign_reference` in `sylvia-app/tests/knowledge_reads.rs` (`knowledge_read_runs.json`: "the large classes file", "its next excerpt", "classes from an exact offset"). |
| Invalid offsets and reply budgets are refused (1, 7 cases) | gap, closed (5 cases) / n/a (2 `bool` cases) | `sylvia-app/tests/reference_text_vectors.rs` over `reference_text_vectors.json`: a negative offset, one past and one at the end, a zero and an over-limit budget, a budget below one character, and the cut character dropped. Python's `True` offset and budget cannot reach Rust's `i64` parameters. |
| Search finds a later or boundary term with exact bounded excerpts; an absent term finds none (1) | covered | Unit tests `a_term_across_a_window_end_is_found_in_the_overlapping_window`, `tied_windows_keep_the_earliest_first`, `the_fast_excerpts_equal_the_reference_on_generated_text`; `search_campaign_knowledge`'s large-file excerpts in `knowledge_read_runs.json`. |
| JSON escaping respects the wire budget with exact continuation (1) | gap, closed | Same vectors: `'\x01\n\\"' x 16000` paged to its end at the default budget, each page by length, SHA-256, `truncated` and `next_offset`; also the Unicode source at 30,000 bytes and an ASCII control. |
| Markdown sections nest and a crowded document's heading references are capped (100, 8 KiB) (1) | gap, closed | Unit test `authority::knowledge::tests::markdown_sections_and_references_match_python`: the nested sections, and 1,000 headings, public and private, with Python's capped references and totals. |

## test_result_card_actions.py (4 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A panel's and a saved card's confirmation name the controlled actor (1) | covered (panel) / GAP (card) | Panel: `sylvia-app/tests/panel_action.rs` `party` scenario ("the party preview with its actor"). No card case runs under a player control scope. |
| A card click uses its saved request, needs its confirmation, replays, refuses another source under the same operation, and records its origin and policy; the saved card is unchanged (1) | covered | `sylvia-app/tests/card_action.rs` over `card_action_runs.json`: the card's preview, a click without confirming, the confirmed click, its replay, another source under the same operation, final database compared; the command route in the `player-action-refusals` session (`execute_player_action`). |
| Forged arguments and busy campaign work are refused without executing (1) | covered | `card_action_runs.json`: "replacement parameters", "a forged source", "a click while the GM session holds campaign work". |
| An old card is checked against the tool's current schema, unavailable and refused, its display unchanged (1) | GAP | Python patches the catalog; no Rust case changes a saved card's tool schema (a rules update would). |

## test_ruleless_play.py (5 tests, 23 cases)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Mechanical language is named; ordinary fiction is not; out-of-character text may explain there are no rolls (3, 22 cases) | gap, closed | `ruleless_mechanics_vectors.rs` now holds Python's 21 sentences, each as a narration block and as text, plus its out-of-character explanation and NPC dialogue (134 cases). |
| The guide is offered only to an admitted No Ruleset DM campaign, with no game-specific vocabulary (1) | covered | `sylvia-app/tests/content_reads.rs`: `ruleset_gm_operating_guide` for the No Ruleset campaigns compared with Python's (the guide's exact text emitted from Python's value), and the Builder writer's `None`. |
| A No Ruleset GM opens with the guide and three tools, slips into mechanics once and is corrected, the world is recorded and survives a reopen (1) | covered (opening, rejection, reopened read) / lane 4 (the correction loop) | Opening: the `ruleless-turn` comparison session (the Interview's No Ruleset choice, `start_dm_session`'s recorded request and tools, a turn). The rejection: lane 4's `sylvia-agent/tests/vectors/check_vectors.json` (`ruleless_mechanics_in_response`, findings, `state_changed` false). The reopened `read_campaign_reference`: `knowledge_reads.rs`. The held reply's correction and release, and the resumed request, are the GM loop (lane 4). |

## test_session_history_pages.py (2 tests, 3 cases)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Recent history pages are bounded and stable as messages arrive, walk back to the complete context, and refuse invalid limits, for a Builder chat and an attached Interview session (1, 2 cases) | covered | `sylvia-store/tests/session_pages.rs` over `session_page_runs.json`: `session_history_page` for a DM session, Builder chats and an attached session at limits 50, 3, 2, 1 and 200, before several cursors and past the end, and the refused limits 0 and 201. Rust reads a page with SQL `LIMIT`, so Python's "only 25 rows decoded" property holds by construction. |
| The activity indicator reads only the attempt's facts (1) | covered | Same run's `activity` part: `session_activity_basis` for saved attempts, compared with Python's. |

## test_session_message_reads.py (9 tests)

Python reuses decoded message rows across reads (`sqlite_session._DECODED_MESSAGES`). Rust has no such cache: every read decodes the rows it selects.

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A scripted session saves and reads exactly the same with reused rows (1) | n/a | Tests the cache against no cache; what sessions save and read is compared with Python by the session-page runs and the comparison sessions. |
| A later read decodes only unseen rows; a rolled-back row is never returned; deleted, rewritten and recreated rows read as saved; concurrent and cross-connection reads stay fresh (8) | n/a | Cache correctness. With no cache Rust cannot return a stale, rolled-back or rewritten row; the reads themselves are compared with Python's in `session_pages.rs` and `sessions.rs`. |

## test_session_reasoning_preferences.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Preferences survive a reopen, a model change and clearing the next-reply effort, for a campaign session and a Builder chat (1, part) | covered | `sylvia-store/tests/sessions.rs` over `session_runs.json` (`update_agent_session_reasoning` on a DM session and a chat, sessions created with saved efforts) and the guided-draft owner runs. |
| A backup keeps the preferences (1, part) | gap, closed | `backup.rs` `a_backup_holds_every_row_of_a_played_profile` saves both preferences on `dm-1` first and compares every row of the copy. |
| Export and recovery keep both preferences without replaying history (1) | gap, closed | `capture_runs.json` on the new `lifecycle` base (Python-made with the test's own `create_sessions`, `provider_default` and `xhigh`): the captures equal Python's; `export_capture.rs` `lifecycle_campaigns_export_and_recover_with_their_sessions` exports with the Rust writer, recovers into a new profile and reads the session back equal, before and after a reopen. |
| The schema-11 upgrade keeps session hashes and history (1) | covered | `python_fixtures.rs` (`v11` to Python's migrated state); the migration only adds nullable columns, its SQL byte-identical (`schema_vectors.rs`). |
| An interrupted upgrade rolls back and reopens (1) | gap, closed | `migration_faults.rs` on the Python-made `v11` fixture, interrupted at `effort`: Python's refusal, the database back at its `made` state, and the retry at Python's `open` state. |
| An invalid preference writes nothing; a stored preference is bound to the session's hash (1) | covered (invalid) / gap, closed (tamper) | Invalid: `session_runs.json` ("Not A Name"). Tamper: `stored_authority_runs.json` `session_reasoning_tampered`, `builder_chat_reasoning_tampered`, `session_next_reasoning_tampered`. |

## test_spatial_preview.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Availability returns a player-known map preview: hidden obstacles change the committed route but not the preview; blocked and unaffordable moves keep honest estimates; a firing preview uses the authored origin and partial exposure (3) | lane 2 (the preview) / GAP (the owner's presentation) | The preview computation is lane 2's (`tactical_grid`, `player_known` scene; `player_action_check_vectors.rs` previews and the tactical-grid vectors). The owner's availability answer with a non-empty presentation is not reached by any Rust case (#569 names it). |

## test_starting_advancement_session.py (1 test)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A Ready replay neither reseeds events nor rewrites the party; the preparation boundary stays until the party is prepared (1, part) | covered | `sylvia-app/tests/guided.rs` over `generate_guided_start_runs.py`'s runs (the begin and its replay, a conflicting replay); `campaign_preparation_boundary` for every campaign of five profiles in `turn_reads.rs`. |
| The GM gets the preparation contract and level-up tools, story progress is refused as preparation pending, an OOC choice question is allowed (1, part) | lane 4 | The GM round's request and tool checks (`sylvia-agent` round, check and turn vectors). |

## test_stored_manifest_reads.py (3 tests, 4 cases)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Repeated reads of a published manifest parse once and return the same value (1) | covered | `sylvia-store/src/manifest_reuse.rs` unit tests (`a_hit_returns_the_kept_parse_without_parsing`, eviction and the 64-entry bound); Rust returns an owned or shared read-only value, so Python's frozen-instance checks have no counterpart. |
| Changed manifest bytes are validated again (1) | covered | The reuse key is the exact canonical text, so changed bytes miss and parse afresh (`failures_are_never_kept`); damaged stored manifests are refused against Python in `package_runs.json` (`damaged_manifest_metadata`, `damaged_manifest_files`). |
| An unpublished or deleted manifest is unavailable after a successful read (1, 2 cases) | covered | "Exact package manifest is unavailable" against Python in `package_runs.json` and `package_read_runs.json`; availability is read from the row every time. |

## test_campaign_act_markers.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Saved act boundaries are private-safe, paged and reopen without duplicates (1) | covered | `sylvia-store/tests/session_pages.rs`: `act_markers` in 11 `session_page_runs.json` page answers (5 non-empty), each page compared exactly, so no private progress summary can appear; every operation reads a freshly opened store. |
| Markdown-only Plans and Builder chats have no invented acts (1) | covered | Same run: the pages of Builder chats and sessions without a structured Plan answer `act_markers: []` as Python does. |

## test_alpha_f6_desktop_ownership.py (21 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The launch handshake: distinct secrets, one-shot verification, wrong, missing and empty responses refused, no issue after verify, bad secret lengths refused (6) | covered | `sylvia-store/tests/launch.rs` `derive_owner_response_matches_python`, `lane_5_vectors_still_hold`, `verify_matches_python`, `lifecycle_misuse_matches_python` (Python's vectors). |
| The secret never appears in a `repr` or log (1) | covered | `launch.rs`: `LaunchHandshake`'s `Debug` text compared with Python's `repr`; `OwnerCredential`'s `Debug` redacts. |
| The owner probe reports free and live; the recover hint is written (3) | covered | `launch.rs` `the_probe_sees_a_held_lock_and_never_keeps_one`, `the_recover_hint_is_written_beside_the_lock`. |
| A second owner is refused with an owner conflict; shutdown releases the lock (2) | covered | `launch.rs` `acquire_owner_locks_before_it_issues` ("already has a live owner", released when the store stops). |
| The supervisor's owner/client/recover decision, command routing, handshake gating and context manager; a client never opens the database (9) | lane 5 | `interfaces/local_owner.py`'s `LocalOwnerSupervisor`. |

## test_private_records_archive.py (5 tests, 13 cases)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A round trip keeps native payload bytes; empty data is no records (1) | covered | `sylvia-store/tests/private_records_decode.rs` (`private_records_decode.json`: "empty", UTF-8, the BOM and UTF-16/32 encodings) and, for encoding, `export_capture.rs` (the private member's SHA-256 and length against Python's) with `archive_validation.rs`. |
| Invalid records are refused without echoing the payload (1, 8 cases) | gap, closed | `private_records_decode.rs`: the seven invalid fields as decode cases (31 cases in all), each `portable_export_invalid_private_records` without the payload. |
| A duplicate identity and mixed attempt statuses are refused (1) | gap, closed | Same vectors: "duplicate identity", "mixed attempt status". |
| Framing and the size bound (1) | covered (framing) / gap, closed (bound) | Framing: "no final newline", "not an object", "duplicate key", "invalid utf-8". Bound: unit test `private_records::tests::the_member_row_and_row_count_bounds_refuse_as_python_does` at the real limits (member, row, row count), each answer recorded from Python's `decode`. |
| Deep JSON in a row or a continuation is refused as `portable_export_invalid_private_records`, not an internal error (1, 2 cases) | gap, closed | `private_records_decode.rs`: "deep row" and "deep continuation" (1,600 levels). |

## test_alpha_f1_neutral_authority.py (56 tests)

Many of these tests register Python callables as mechanics (`AuthorityOwner.register_tool`, which only tests call; retired in #570). Rust runs only packaged mechanics, so what those callables return (private channels, malformed results, exceptions) has no Rust counterpart. The packaged runtime's own failures are lane 2's (`package_mechanic` vectors).

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A neutral action is atomic and idempotent; its identity is a durable replay key; a new transport key binds; a reused key or identity for other content fails closed; a fresh owner replays the durable key (6) | covered | `sylvia-app/tests/action_execution.rs` (`action_execution_runs.json`: the move, its replay with its own key and with a new transport key, the reused key and identity refused) and `sylvia-store/tests/actions.rs` (`action_runs.json`, the database dump compared after every run, each operation on a reopened store). |
| Another owner, the wrong writer, a stale revision, an unavailable tool, parameters outside the schema and an inactive campaign are refused before any chronology (6) | covered | `action_execution_runs.json`: "Command owner does not hold this application authority", "Command writer is not authoritative", "Expected campaign revision is stale", "Package tool is inactive or unavailable", "Tool parameters do not match the exposed operation schema"; `action_runs.json`: "Campaign lifecycle blocks mutation"; final databases unchanged. |
| A participant reference from another campaign is refused (1) | covered | Rust passes the command campaign's own participants to `validate_references` (`sylvia-app/src/authority/actions.rs`, `basis.participants`), and `schema_admission_vectors.rs` compares 78 `cross_campaign_reference` refusals ("Participant reference is outside the command campaign") with Python's. |
| A mid-transaction failure rolls back every record (1) | covered | `action_runs.json` ("fault before commit", database compared). |
| A tool failure, a mechanic's private channels, malformed results and internal exceptions collapse to one safe failed action that never persists the private text (10) | n/a (registered callables) | They come from Python callables registered with `register_tool`; Rust has no such seam. Persisted private channels are refused at startup: `stored_authority_runs.json` `state_value_private_channel`; the packaged runtime's failures are lane 2's. |
| A successful no-op has paired tool chronology and no mutation (1) | covered | `action_execution_runs.json` legal moves and `action_runs.json`, the events and mutations compared through the database dump. |
| Nested parameters are one owned canonical snapshot; reference admission is recursive and schema-declared, `additionalProperties` included; the registered schema is owned before admission (5) | covered | Reference and schema admission: lane 1's `sylvia-domain` schema-admission vectors and `stored_authority_runs.json` ("Tool parameter 'Participant aki' contains undeclared field 'x'", "'Participant bo.name' is shorter than its minimum length"). |
| Concurrent commands on one campaign serialize before revision admission; campaigns' lanes, state and idempotency stay isolated (2) | gap, closed | `sylvia-app/tests/action_concurrency.rs`: two copies of Python's first Riichi move race at one revision; one commits Python's receipt, the other is `StaleRevision`, the campaign advances once. `sylvia-store/tests/campaign_isolation.rs`: one campaign's lane, work and transition never hold up another's, while the same campaign's lane waits. Action, idempotency and event reads are keyed by campaign (`WHERE campaign_id = ? AND ...`). |
| A direct runtime-style SQLite open, a second owner process, and a schema-1 database without the F1 schema are refused; close quiesces an admitted action before releasing the lock (4) | covered (owner, close) / gap, closed (schema 1) / n/a (direct open) | Second owner: `launch.rs` `acquire_owner_locks_before_it_issues`. Close: `sylvia-app/tests/owner_close.rs`. Schema 1: `migration_faults.rs` `a_schema_1_database_without_the_f1_schema_is_refused` (Python's refusal, recorded from its owner). Direct open: Rust has no store constructor besides `open_for_application_owner`. |
| An exact package lock round-trips; identities are immutable; the closure may be empty but a non-empty one needs one primary; one identity per logical package; no duplicate dependency; dependency order deterministic; sorted representation required (8) | covered | Lane 1's `PackageLock` domain vectors (`sylvia-domain` package library vectors); persistence and reload through `campaigns.rs` and `stored_authority_runs.json` (`dependency_order_gap`, `dependency_kind_blank`, `package_sha_uppercase`). |
| A no-rules campaign has an empty closure and no mechanics surface (1) | covered | `content_reads.rs` (No Ruleset campaigns' catalog and guide) and the `ruleless-turn` session. |
| The snapshot is one coherent read (1) | covered | `snapshots.rs` (`snapshot` and display reads against Python on eight profiles); Rust reads a snapshot in one transaction (`snapshots.rs` source). |
| The catalog executes only the exact locked identity and reloads it (1) | covered | `content_reads.rs` catalog reads against Python, and `action_execution_runs.json` (an unavailable tool refused). |
| Migration identity is deterministic and fails closed; constraint corruption, broken foreign keys, an incomplete lock closure, logical revision and chronology corruption, lifecycle, writer and turn corruption, whitespace in identities and non-canonical JSON bytes are refused at startup (8) | covered | `schema_vectors.rs` (migration digests and identities) and `stored_authority.rs` over 278 damaged-profile cases (`foreign_key_orphan`, `revision_gap`, `revision_authorities_swapped`, `message_chronology_gap`, `writer_illegal_for_lifecycle`, `second_open_turn`, `campaign_name_padded`, `state_value_not_canonical` and the rest). |
| Unsafe campaign-creation payloads are refused atomically; collections are owned once; an unlocked participant package is refused (3) | covered | `sylvia-app/tests/create_campaign.rs` and `campaign_creation.rs` (refusals, final database compared); `stored_authority_runs.json` `participant_foreign_package`. |
| Identities with surrounding whitespace are refused at every boundary and at startup (2) | covered | Lane 1's identity vectors (`sylvia-domain` `validate_authority_identity`); startup: `stored_authority_runs.json` (`campaign_name_padded` and the adaptation whitespace cases). |
| An action keeps its historical package pin and refuses a lock swap (1) | gap, closed | `stored_authority_runs.json` `action_pin_lock_swap`: Python's swap (membership and `lock_hash` to 2.0.0 under an action pinned to 1.0.0), `schema_identity_mismatch` at startup in both. |
| A mechanic's context gets a detached, immutable participant projection (1) | lane 2 | The package runtime's context (`package_mechanic`). |

## test_alpha_f5_campaign_lifecycle.py (30 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A campaign before its Interview has no construction basis, and the read does not migrate it (1, 2 cases) | covered | `sylvia-app/tests/guided.rs` (`generate_guided_start_runs.py`: the basis read before anything exists). |
| `confirm_new_campaign` makes a stable revision-0 identity; quick start and customize converge through begin and complete construction (2) | covered | `sylvia-app/tests/create_campaign.rs` and `campaign_creation.rs`; construction through `construction_handoff.rs` and the `campaign-construction` comparison session. |
| Participants are validated with package and schema proof, or quarantined (1) | covered | `create_campaign_runs.json`, `guided/party_runs`, `participant_mutation_runs.json` (quarantined participants), `stored_authority_runs.json` (quarantine evidence cases). |
| A semantic break uses an optional human-reviewed Builder candidate (1) | n/a | `adapt_participant_artifact` and `require_builder_human_review`, which only tests call (retired in #570). |
| Rename, archive (quiescence: idle turns survive, running work blocks), restore from archive, trash (indefinite tombstone, across reopens), restore from trash; lineage recorded; an exact replay returns the same result (8) | covered | `sylvia-app/tests/lifecycle.rs` over `lifecycle_runs.json` (`rename_campaign`, `archive_campaign`, `restore_archived_campaign`, `trash_campaign`, `restore_trashed_campaign`, `busy` operations holding campaign work, replays, the seams before and after commit, the database compared). |
| Purge needs the exact confirmation and a tombstoned campaign, and is irreversible (2) | covered | `purge_runs.json` (refusals: confirmation, a campaign not yet trashed, a stale revision; then the purge and its replay). |
| A backup is a readable coherent copy (1) | covered | `sylvia-store/tests/backup.rs` over `backup_scenarios.<platform>.json` (the copy's schema state). |
| Export is a deterministic self-contained archive with package bytes and the lock manifest, and no private reasoning unless chosen (3) | covered | `sylvia-store/tests/export_writer.rs` (the published archive's bytes exact) and `export_runs.json` (with and without private records). |
| An attempt that failed before canonical output does not block export (1) | gap, closed | `capture_runs.json` on the `lifecycle` base: `campaign-interrupted-export`, made by Python's own test steps (an interrupted narration attempt, the turn completed), captured as Python captures it; `lifecycle_campaigns_export_and_recover_with_their_sessions` exports and recovers it in Rust. |
| Export is refused below schema 6 (1) | covered | `export_capture.rs` (the `v4` profile). |
| Recovery after a purge restores the original identity; a collision blocks (2) | covered | `recovery_runs.json` (the `purged` root's story archive; replays and reuse with another archive). |
| Startup refuses a corrupted database and a broken revision relationship (2) | covered | `stored_authority.rs` (`foreign_key_orphan`, `revision_gap` and the rest). |
| Upgrading from schema 3 through 12 keeps predecessor truth (1) | covered | `python_fixtures.rs` (v3 to v12). |
| Trashing keeps shared package bytes (1) | covered | `lifecycle_runs.json` (trash, the database compared, package rows included). |
| The admitted F5 source is synthetic; the probe map names exact behaviour (2) | n/a | Checks on Python's own test suite. |
| Archive is refused while work is active, then accepted for the same idle turn (1) | covered | `lifecycle_runs.json` (`busy` archive, then the archive). |

## test_alpha_f5_smoke_backup.py (16 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| An optional private export recovers only the selected records (1, 2 cases) | covered | `export_runs.json` (with and without private records) and `recovery_runs.json` (the story archive with its private records, the final database compared). |
| A database backup keeps every selected authority record as an independent copy (1) | gap, closed | `backup.rs` `a_backup_holds_every_row_of_a_played_profile`: every table's rows in the copy. |
| A failed export (partial write, failed publication) keeps the prior archive and can retry (1, 2 cases) | covered | `export_writer.rs` (a fault at the first and last call of every stage, a replacement of an earlier export, what is left under `exports/`). |
| A tampered private member is refused before the campaign is inserted; a failed private recovery rolls back and can retry (2) | covered | `archive_validation.rs` (`private_misplaced`, `private_bad_line`, `private_foreign_session`, `private_without_format`) and `recovery_runs.json` (faults before and after the commit, then the replay). |
| Export and recovery under the original identity; a collision blocks (2) | covered | `recovery_runs.json`. |
| An F3 database migrates to F5+ when lifecycle is used (1) | covered | `python_fixtures.rs` (`v3`, opened then advanced by a campaign operation). |
| Schema 7 stays inside its caller's transaction (1) | covered | `python_fixtures.rs` (`campaign` states: the advance inside `BEGIN IMMEDIATE`). |
| Schema 9 materializes legacy DM evidence into Campaign State atomically (1) | gap, closed | `sylvia-store/tests/continuity_migration.rs` over `generate_continuity_migration_vectors.py` (the test's own fixture): `apply_continuity_migration` writes Python's rows in the caller's transaction, and a rollback leaves no continuity table. |
| A material upgrade keeps one ordinary, reopenable predecessor copy (v3 to v6, v3 to v4 on first session use, v5 to v6 at startup) (3) | covered | `python_fixtures.rs` (the pre-migration copies Python wrote, compared). |
| Recovery binds a path-free migration provenance; export refuses a re-signed provenance (2) | covered (recovery) / gap, closed (re-signed) | Recovery: the exported bytes match Python's (`export_writer.rs`) and the recovery runs compare the final database, receipt included. Re-signed: `archive_validation.rs` `manifest_provenance_migration_hash`, `manifest_provenance_migration_dropped`, `manifest_provenance_extension_renamed`. |
| A prior portable format is recovered with its source version; a mismatched lineage is refused (1, 2 cases) | gap, closed | `validation_runs.json` `prior_v{9,10,11}_{matching,mismatched}_lineage` (the test's own reconstruction): the matching ones valid and the mismatched `portable_export_invalid_migration_provenance` (`archive_validation.rs`); the owner's recovery replay recovers them in its `damaged` root, v9 into the database compared with Python's. |

## test_alpha_f6e_owner_session_transport.py (51 tests)

Every test runs Python's real owner process over its pipe (`_OwnerHarness`). The transport, provider configuration, model selection, streams, steering, stops and shutdown are lanes 4 and 5; the rows below name the lane 3 groups and hand the rest back.

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Display history over the transport returns pages without the full context (1) | covered | `session_pages.rs` and the `session-reads` comparison session (`session_history_page`). |
| A deleted Builder chat removes only its workspace and history (1) | covered | `sylvia-store/tests/builder_chat_owner.rs` (`builder_chat_owner_runs.json`: `delete_builder_chat`, the workspace tree and database compared). |
| The owner's confirmation creates the selected Builder session atomically (1) | covered | `create_campaign.rs`, `campaign_creation.rs` and the `campaign-construction` session. |
| Archive and restore through the transport with the designated session (1) | covered | `lifecycle_runs.json`; the transport is lane 5's. |
| Builder source ingestion is path-private, durable and web-gated (1) | covered | `builder_source_ingest.rs` and the `builder-sources` comparison session (lane 5's, `same` on both platforms after #552). |
| A failed purge is retryable and reconciles after a restart; an uncertain outcome stays quarantined until the exact replay (2) | covered | `purge_runs.json` (faults before and after the commit, the replay) and `reconcile_runs.json`. |
| A purge refused during active Builder work leaves the sources unquarantined (1) | gap, closed | `purge_runs.json`: a purge while the campaign's work is held answers `campaign_work_in_progress` with the workspace untouched (the owner's purge replay in `commands/campaigns.rs`). |
| An old purge's replay cannot delete the sources of a campaign recovered as a new generation (1) | gap, closed | `purge_runs.json`: the purged story campaign recovered from an export made before it was trashed, a source written in the new generation, and `purge-1` replayed: its receipt answers and the source stays. |
| Finalizing without the Builder's Plan file is refused, leaving the Builder the writer (1, 2 cases) | covered (empty) / gap, closed (missing) | `sylvia-owner` unit test `the_campaign_plan_file_is_refused_as_python_refuses_it`: missing, a folder, empty, whitespace, invalid UTF-8, oversized, and at the limit. Finalize reads the Plan before it writes anything. |
| A manual retry reuses its action and settles the Campaign File again; a retry whose publication failed keeps its checkpoint across a restart (2, 4 cases) | covered | `sylvia-app/tests/narration_retry.rs` (`manual_retry`, the checkpoint and its publication fault) and the `fail-retry` comparison session. |
| The bundled SRD is preinstalled once on a fresh owner (1) | covered | `sylvia-owner/tests/preinstall.rs` (once, again on reopen). |
| The transport's display reads and their cancellation; testing startup's Full Audit; the owner's model switch, its once-only model and its refusal during generation; the safe model list, the data folder's models and provider settings; LM Studio discovery; a DM created without a Builder artifact; a submission's talk (13) | lane 5 / lane 4 | `interfaces/owner_process.py` and the provider configuration (`config/*`, `provider/*`). |
| Independent Builders (participant, Interview, character, general), the Builder turn's reads, content discovery on demand; Builder streams, steering, truncation, reattachment, disconnect grace and generation claims; the persistent Builder's tools after the DM starts; the No Ruleset DM's Plan; stops and shutdowns cancelling live providers and fencing output; a stop overtaking a submission or a blocked retry; the first heartbeat's attachment window (24) | lane 4 / lane 5 | The Builder agent and GM loop (`agent/*`, lane 4) and the owner process (lane 5). |

## test_fc_campaign_journey.py, test_fc_campaign_progress.py, test_fc_party_combat.py (1 test each, parametrized)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A release journey through the desktop's Interview and Builder commands: a sparring debt admits its opponent and starts combat (journey); a two-act campaign completes and keeps the player's ending choice (progress); a built party shares Initiative, attacks, recovery and a saved ending (party combat) (3) | gap, closed (to the encounter) / GAP (named limit: turn-by-turn combat) | Comparison sessions from `crates/sylvia-compare/fixtures/fc-journeys/generate.py`, each started through the desktop's own commands (the Interview, a level-2 Fighter published in the Character Builder, Ready and Begin): `fc-campaign-progress-finish` and `-continue` play the progress journey whole (both acts, the premature ending refused, the act markers, the ending and the choice); `fc-campaign-journey` admits Dera Flint through the GM's tool; `fc-party-combat` builds a Player Character and a companion and prepares the Multiattack guard. Rust is the same as Python on Windows and Linux. Limit: the encounter start and the turns after it follow initiative, which is seeded from random action identities, so two Python runs differ in order, phase and row order; a deterministic-identity variant is estimated separately. |

## test_player_action_availability.py (11 tests, 16 cases)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The checker and previewer evaluate Python's recorded contexts (all) | covered | `sylvia-app/tests/player_action_check_vectors.rs` `recorded`: contexts kept from this file's own runs (`RECORDED_TESTS`, up to four per tool), replayed through `materialize_player_action_checker` and `_previewer`. |
| A non-map preview is read-only and returned only after eligibility (1) | gap, closed | `panel_action_runs.json` scenario `preview` (the test's `checks`, `calculations` and `preview` controls): the eligible check with its preview and the refused one; the final database equals the base (`panel_action.rs`). |
| The preview scalar budget is bounded and read-only (1, 2 cases) | gap, closed | Scenarios `budget_24` (available, the preview's last value) and `budget_25` (unavailable, no preview). |
| Checks do not execute; a spent action disables its old card (1) | gap, closed | Scenario `spent` (`_one_move`, the card, the "already spent" check): checks and a preview before the move, the move, checks after it, its retry, checks at the stale revision, the card's preview and click, and another move, each refused as spent. The reopen is not repeated: Rust reads the spent state from the database on every call. |
| Runtime preconditions gate the preview without their template (1) | gap, closed | Scenario `precondition`: the checks ("This action's prerequisites are not currently met", not the private error) and the refused preview. |
| Invalid or impure checks fail closed (1, 3 cases) | gap, closed | Scenarios `bad_check_0` to `_2` (a roll, a missing value, effects on a check): the checks and the move refused, nothing written. |
| The batch transport rechecks a busy scope and a hidden selection (1) | gap, closed | Scenario `batch`: a known and a hidden actor in one batch (the hidden one is not named), the same while the GM session holds campaign work (`holding_session`, "Sylvia is responding"), and again after. |
| A path-bound control uses the complete owner scene (1) | gap, closed | Scenario `path` (`path_binding=True`): the checks and the move routed around the hidden occupant; the final database holds Python's path. |
| Path binding cannot disclose a hidden occupant before admission (1, 2 cases) | gap, closed | Scenarios `hidden_occupant_none` and `_required`: the preview, the checks and the refused move (`panel_action_invalid`). |
| The confirmation binds the known intent when the full route differs (1) | gap, closed | Scenario `known_intent`: two identical previews, then no token, an invalid token, the token under another operation, for another destination and at a later revision (refused), the confirmed move and its retry without the token. Python's dice-state assertion has no Rust counterpart to read; the final database is Python's. |
| Spatial readiness uses the known route cost without effects or private output (1) | gap, closed | Scenario `route` (`_route_controls`): the four route checks, a move with no route, a move too far, and the affordable move (its receipt, without `_path`). |
| Player queries cannot mutate or roll (1, 3 cases) | gap, closed | Scenarios `impure_query_0` to `_2`: a spatial mutation, a state write and a roll, each refused in the checks and the move. |

## test_safe_file_adapter.py (18 tests, 29 cases)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The first native path prepares, reopens, backs up, exports and migrates (1) | covered | `python_fixtures.rs` (the fresh profile and its pre-migration copy, Python's states), `backup.rs` (`new_target`, and every row of a backup), `export_writer.rs` (the archive's bytes equal Python's) and `export_capture.rs` `lifecycle_campaigns_export_and_recover_with_their_sessions`. |
| A refused backup publication keeps the prior backup and leaves no temporary (1) | gap, closed | `sylvia-store` unit test `publication_fault_tests::a_refused_backup_publication_keeps_the_prior_backup_and_no_temporary`, through the test-only `safe_file::publication_fault` (Python's `_publish_backup_file` patch). |
| An uncertain backup durability is reported, not claimed (1) | gap, closed | `an_uncertain_backup_durability_is_reported_not_claimed`: published, then reported uncertain; the copy kept, no temporary. |
| An uncertain pre-migration backup stops the migration, which can retry (1) | gap, closed | `an_uncertain_pre_migration_backup_stops_the_migration_and_can_retry`. |
| Export publication outcomes preserve or retain honestly (1, 2 cases) | gap, closed | `export_publication_outcomes_preserve_or_retain_honestly`: a refused publication keeps the prior archive; an uncertain one keeps the new, valid archive. |
| A temporary claim never reuses an existing name (1) | gap, closed | `a_temporary_claim_never_reuses_an_existing_name`, through the test-only `backup::backup_fault::offer_first`. |
| A failure after the claim removes only the owned temporary (1) | gap, closed | `a_failure_after_the_claim_removes_only_the_owned_temporary` (`backup_fault::set_unverifiable`): `backup_verification_failed` with no supplemental codes. |
| A backup refuses the live database and its artifacts (1, 3 cases) | covered | `backup.rs` over `backup_scenarios.*.json`: `target_is_source`, `target_is_source_wal`, `target_is_source_lock`. |
| Mount types use the longest match and the latest shadowing mount (1, 7 cases) | covered | `safe_file.rs` `mount_types_and_classification_match_python` over `safe_file_vectors.json`: longest matches, prefixes off a path boundary, later mounts shadowing earlier ones, octal escapes, malformed lines. |
| Only local journalling filesystems are admitted (1, 9 cases) | covered | Same test: `classify_filesystem` for every type named, and `None`. |
| Unsupported platforms refuse before touching the filesystem (1) | n/a | `safe_file/unsupported.rs` answers lexically unsupported for every target, and is compiled only for platforms the Rust build does not target. |
| Linux refuses link targets and hardlink aliases (1) | covered (symlinks) / gap, closed (hardlink, export link) | Symlinked target and parent: `backup_scenarios.linux.json`. All of Python's cases, the hardlink alias and the export to a symlink included: `publication_fault_tests::linux::link_targets_and_hardlink_aliases_are_refused`. |
| Linux refuses tmpfs destinations (1) | covered (backup) / gap, closed (export) | Backup: `backup_scenarios.linux.json` `tmpfs_volume`. Both: `linux::tmpfs_destinations_are_refused`. |
| The Linux temporary is private and never follows a planted link (1) | gap, closed | `linux::the_temporary_is_private_and_never_follows_a_planted_link`. |
| Linux cleanup never unlinks a file that took the claimed name (1) | gap, closed | `linux::cleanup_never_unlinks_a_file_that_took_the_claimed_name`, through the test-only `backup_fault::set_before_main_cleanup_disposition`. |
| Linux publication syncs the pinned directory (1) | gap, closed | `linux::publication_syncs_the_pinned_directory`, through the test-only `safe_file::linux::sync_fault`. |
| A failed Linux directory sync reports uncertain durability (1) | gap, closed | `linux::a_failed_directory_sync_reports_uncertain_durability`. |
| Linux publication refuses a replaced parent directory (1) | gap, closed | `linux::publication_refuses_a_replaced_parent_directory`. |

## test_alpha_f5_smoke.py (1 test)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Rename, archive, restore, trash, restore from trash, and purge only with the exact confirmation, each with its revision (1) | covered | `sylvia-app/tests/lifecycle.rs` over `lifecycle_runs.json` (the same five operations on three campaigns, revisions and refusals) and the owner's purge replay over `purge_runs.json` (the inexact confirmation refused, the purge of a trashed campaign). |

## test_private_session_reopen.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A private tool reference reopens with its withheld parameters and still refuses a changed tool, package, visibility or parameters (1) | gap, closed | `stored_authority_runs.json` on the new `refs` base (the test's own Riichi table and session, built by `generate_stored_authority_runs.py`): `refs_untouched` opens; `dm-riichi_reference_tool_name`, `_package_sha256`, `_visibility`, `_parameters` are each `schema_identity_mismatch` (`stored_authority.rs`). |
| A public tool reference cannot omit its parameters (1) | gap, closed | Same base: `dm-clock_reference_parameters`, `schema_identity_mismatch`. |

## test_alpha_f3_package_publication.py (15 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The player-facing projection excludes a surface sourced from the private campaign plan (1) | covered (lane 1) | `crates/sylvia-app/tests/package_library_vectors.rs`, the `projected` surfaces: the clockwork surface sourced from `{"kind": "campaign_plan", "path": ["campaign_plan", "objectives"]}` projects nothing, Rust's bytes equal to Python's (lane 1's part 5 PR, 2cc5d689). |
| The manifest content root is canonical and archive bytes are not authoritative; duplicate, non-finite, missing, extra, mismatched and aliased content refused; invalid closures fail closed; the closure is one primary, typed, namespaced and ordered; manifest capabilities govern identity (5) | covered (lane 1) | `package_library_vectors.rs`, the `publication` section (lane 1's part 5 PR, 2cc5d689): the tests' own archives installed through `install_package_archive`, each lock or refusal equal to Python's. The stored and deflated or reordered archives give one lock and closure; duplicate, NaN, missing, extra, mismatched and the five aliased members are refused, as are the five invalid closures; the four-package closure is ordered primary, left, shared, right; the manifest governs the identity. |
| Install publishes a complete candidate without activation and stores only safe metadata (1) | covered | `packages.rs` over `package_runs.json` `install`: staging, publication, the candidate, its manifests and declarations, no campaign touched, and the final database equal to Python's (so no private source text is stored that Python's lacks). |
| A dependency-bearing reinstall reuses the exact immutable closure and keeps both candidates (1) | covered | Same run: the Riichi closure (a ruleset and its dependent setting) published as `install-1` and `install-2`, two candidates with one closure hash, the shared manifests stored once (database compared). |
| Publication reads are bounded and hash-exact (1) | covered (staging) / n/a (consumer reads) | Staging: chunk counts in `package_runs.json` and `damaged_staging_oversized_chunk` (a chunk over `PACKAGE_CHUNK_LIMIT`). The consumer read (`consume_package_blob`) is retired: only tests call it (ledger, lane 3). |
| The authority cannot reference an unpublished closure (1) | covered | The foreign keys are schema text, which `schema_vectors.rs` and `python_fixtures.rs` pin to Python's exact SQL. |
| Bytes-first crash, dedup and mismatch preserve authority; the reclaimer's interleaving (1) | covered (crash, retry) / n/a (reclaimer) | `package_runs.json` `retry_and_fault` (a fault before publication, the staging kept, the retry) and `staging_damage`. The reclaimer (`reclaim_package_bytes`) is retired: only tests call it. |
| An in-progress verified read survives the reclaimer (1) | n/a | `consume_package_blob` and `reclaim_package_bytes` are retired (only tests call them). |
| Reclamation protects every root (1) | n/a | Same: the reclaimer and the recovery-root helpers are retired. |
| Startup refuses blob, candidate, lock, lineage, reference and privacy corruption (1) | covered | `package_runs.json` `damaged_blob_*`, `damaged_manifest_*`, `damaged_candidate_*`, `damaged_staging_*`, and `stored_authority_runs.json`'s lock and reference cases. |
| The exact F2 schema migrates without inventing package bytes (1) | gap, closed | `sylvia-store/tests/f1_migration.rs` over `generate_f1_migration_vectors.py` (the F2 test's own `_f1_seed`): the Rust owner reaches Python's migrated database, schema and every row, with no package row added. |
## test_alpha_f3_package_activation.py (15 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| An empty campaign activates a dotted multi-package closure with new state, and replays; undeclared or ambiguous state is refused atomically (2) | covered | `sylvia-app/tests/activation.rs` over `activation_runs.json`, built from this file's own fixtures: scenarios `dotted`, `undeclared`, `ambiguous` (answers and final databases). |
| The catalog follows the active lock's capabilities, state, turn, writer, transition and exact schema; declaration availability reads nested state and missing negation; No Ruleset and synthetic campaigns have no undeclared mechanics; unrelated changes leave the projection alone (4) | covered | `content_reads.rs` over `content_read_runs.json`: `catalog` for every campaign on three profiles (Riichi DM and Builder campaigns, No Ruleset campaigns, a synthetic package) compared with Python's; the GM tool lists in every comparison session's model requests; nested-state and missing predicates in lane 1's `package_library_vectors.rs` (`state_predicates_match`); the catalog's transition refusal below. |
| Activation refuses existing work and an incomplete turn without queueing (1) | covered | `activation_runs.json` `versioned`: activation before the turn completes and while the session's work is held. |
| A reserved transition refuses new actions, narration, retry and catalog admission (1) | gap, closed | `sylvia-store/tests/campaign_isolation.rs` `a_reserved_transition_refuses_new_work_admission_and_another_transition`: new work, admission and a second transition each refused in Python's words, another campaign unaffected, the campaign free again once released. |
| A failed migration before the commit, and a confirmed rollback, keep the old authority across a reload (1) | covered | `versioned`: a migration that raises, a flat key, an undeclared namespace, a failure before the commit (final database compared). |
| A commit exception resolves a confirmed rollback, a durable success and an incoherent outcome (1) | covered | Scenarios `rolled-back`, `durable`, `incoherent` (the test's `_ActivationCommitProxy`). |
| A successful activation switches state, lock, lineage, catalog and revision atomically (1) | covered | `versioned`'s activation and its second activation back, the final database compared row for row. |
| The activation identity resolves a duplicate, a collision, a lost acknowledgement and an uncertain commit without repeating (1) | covered | `versioned`'s replay and conflicting replay; `lost-ack` (raised after a durable commit, then replayed); a replay never runs its migration again. |
| The identity lookup precedes candidate, revision and closure admission (1) | covered | The replays repeat the lock their activation was given at a later revision and still answer the receipt (`versioned`, `lost-ack`). |
| Startup refuses each strict activation-result disagreement (1) | gap, closed | `stored_authority_runs.json` on the `activated` base (`versioned`'s final database): `activation_result_old_lock_id`, `_new_lock_id`, `_resulting_revision`, `_status`, `_campaign_id`, `_activation_id`, `_payload_sha256` each `schema_identity_mismatch`; `activated_untouched` opens. |
| The readable install, activation, recovery and reclamation probe (1) | covered (install, activation, recovery) / n/a (reclamation) | Install: `packages.rs`; activation: `activation.rs`; recovery: the recovery runs. The reclaimer is retired (only tests call it). |

## test_alpha_f2_event_protocol.py (16 tests)

Each test registers a Python clockwork mechanic through `_open_owner`; what each checks is the
owner's narration, projection and replay, which the vectors below exercise on packaged mechanics.

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Provisional THINK and TALK commit only at channel boundaries (1) | covered | `sylvia-app/tests/narration_attempts.rs` over `narration_attempt_runs.json` (emit, flush, bind, complete, the replay between) and `player_projection.rs` (a live attempt's provisional prose). |
| The player projection collapses THINK and tool cards by default (1) | covered | `player_projection.rs` over `player_projection_runs.json` (`card`: a narration's THINK and TALK and the move's card, the projection compared whole). |
| A pending tool call becomes one atomic call-and-result unit (1) | covered (the unit) / n/a (the blocking callable) | `action_execution.rs` compares each action's call and result events, committed together, in the final database; the test's mechanic that blocks on threads is a registered Python callable (`register_tool`, test-only). |
| Success, failure, refusal and no-op each have one safe tool card (1) | covered | `action_execution.rs` (committed moves and every refusal, events compared), the `failed` stored-authority base (a failed action's one card), and the projection runs. |
| A private trace is denied by default and never reaches canonical events or SQLite; an opted-in trace is the current owner session's only; a restart erases traces and provisional state but replays canonical (3) | covered | `sylvia-store/tests/admin_audit.rs` (traces captured only with full audit, in owner memory, Python's order); `narration_attempt_runs.json`'s reopened phases (a new owner remembers no attempt) and the `reopen` comparison session (canonical replay after a restart); the `admin-commands` session (the inspector commands). |
| Reconnect before the grace replays without cancel or duplication; grace expiry cancels once, discards incomplete prose and offers Retry (2) | covered | `narration_attempt_runs.json`: disconnect, reconnect, status and expire with a five second grace, and the interruption reads; cancels counted per attempt. |
| A manual Retry narrates the stored action result without rerunning mechanics; a duplicate Retry identity is idempotent across a reload (2) | covered | `narration_retry.rs` over `narration_retry_runs.json` (`manual_retry`, its replay, the failed Retry's checkpoint) and the `fail-retry` session. |
| Response blocks refuse unsafe channels and later text (1) | covered | `narration_attempt_runs.json`'s emits with response blocks (a THINK block, a different text, an aside, a run then more text), each refused as Python refuses it. |
| An interruption never triggers a provider fallback or an invisible continuation (1) | covered | The `fail-retry`, `stop-redirect` and `opening-retry` sessions record every model request: after an interruption both owners send exactly Python's requests, none more. |
| The sequence replay after an acknowledgement is gap-free and excludes private and provisional data (1) | covered | The replay steps in `narration_attempt_runs.json` and the projection pages (`after_sequence`) in `player_projection_runs.json`. |
| An exact F1 database migrates without changing its F1 snapshot (1) | gap, closed | `sylvia-store/tests/f1_migration.rs` (the test's own `_f1_seed`): Python's migrated database, schema and every row. |
| An attempt identity with canonical output is refused after a restart; a stored noncontiguous chronology is refused (1) | covered (reuse) / gap, closed (chronology) | Reuse: `narration_attempt_runs.json` ("Narration attempt already has canonical output"). Chronology: the last phase now saves narration for `ax` at ordinal 1, as the test's `append_narration_segment(ordinal=1)` does; its start is refused ("Stored narration attempt chronology is invalid") and nothing is registered. |

## test_alpha_f6c_canonical_frontend.py, the ten owner-side tests (from lane 1)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A No Ruleset campaign is created through the command bus; the campaign index projects through the bus (2) | covered | `create_campaign.rs` and `campaign_creation.rs` (the owner's create and confirm), `sylvia-store/tests/campaigns.rs` (`campaign_index` against Python's), and the `campaign-construction` and `ruleless-turn` sessions through the owner's commands. |
| The projection holds TALK, THINK and tool cards but no private events; THINK and tool cards are collapsed by default; inspector traces never reach it (3) | covered | `player_projection.rs` over `player_projection_runs.json` (the projection and its pages compared whole), and `admin_audit.rs` (traces only in owner memory). |
| Stop cancels through the authority command; a manual Retry routes through the bus; reconnect replays canonical and provisional output; a failure never retries automatically (4) | covered | The `stop-redirect`, `fail-retry`, `stream-leases` and `opening-retry` sessions (Stop of a held reply, the Retry offer and its Manual Retry, disconnect and reconnect with the replay, no request after a failure but Python's), and `narration_attempts.rs` / `narration_retry.rs`. |
| A stopped session stays projected for lifecycle controls (1) | covered | The `gm-stops` session: after `stop_agent_session`, the history, the player projection and the campaign index (not playable, `stopped`) as Python answers them. |

## Files that belong to other lanes (not audited here)

| File (tests) | Lane | Why |
| --- | --- | --- |
| `test_desktop_update_atomic_admission.py` (3), `test_desktop_update_preparation.py` (5), `test_desktop_update_recovery.py` (10), `test_desktop_update_recovery_service.py` (8), `test_desktop_update_retry.py` (7) | 5 | `application/desktop_update/*` (lane 5's ledger); the owner lock they import is only the update helper's guard. |
| `test_webui.py` (3) | 5 | `interfaces/webui`. |
| `test_builder_search_files.py` (5) | 1 | `tools/_builder_handlers` and `infrastructure/package_archive`; no lane 3 module. |
| `test_package_archive_streaming.py` (3) | 1 | `infrastructure/package_archive` only. |
| `test_srd_attack_spell_consequences.py` (13), `test_srd_lite_areas.py` (10), `test_srd_lite_attack_geometry.py` (3), `test_srd_lite_false_life.py` (5), `test_srd_lite_multicaster_persistence.py` (1), `test_srd_advancement_result_cards.py` (2) | 2 | SRD and SRD Lite package mechanics (`runtime`, `dice`, the effect executor, the package's result cards); the owner is only their harness. |
