# Lane 5 Python test audit

The Python tests checked the Python code. Since the cutover (main b69b31a9, PR #576) players run the Rust
owner and host, so each situation those tests checked must be checked against Rust, or named as a gap. This
is lane 5's share: the files in `test-audit/lane-5.txt`, the groups lane 3 passed on from
`test_alpha_f6_desktop_ownership.py` and `test_alpha_f6e_owner_session_transport.py`, lane 1's three handshake
tests from `test_alpha_f6c_canonical_frontend.py`, the stream-lease tests lane 4 agreed lane 5 takes, and the owner side
of three groups lane 4 handed over (G-KEEP: kept ChatGPT threads, Claude Code's kept process, the Builder capacity notice).

**Method.** Each test was read and grouped by the situation it checks. A group is **covered** only when the
named Rust test, vector file or comparison session was read and found to exercise that situation, not just the
same function. **n/a** is Python-only tooling, CI, release scripts or code Rust does not ship. Everything else is a
**gap**, including any group whose evidence was not confirmed. Gaps closed here follow the port's rules: vectors
generated from the snapshot, or a comparison session recorded from the Python owner.

## Totals

Python files: 88 on the list (676 tests), plus the groups passed on by lanes 1, 3 and 4.

| | Groups |
| --- | --- |
| Covered | 171 |
| Not applicable (in the tables) | 9 |
| Gaps found and closed (parts 1 to 4) | 106 |
| Gaps moved to lane 4 (G-CDX) | 4 |
| Gaps left to the Friday installed-app check (flagged) | 13 |
| Gaps still open | 50 (33 distinct gap ids) |

Whole files classified without a table: 25 tooling files (not applicable), 12 release-payload
files or cases (not applicable to the owner, **flagged**: the Rust release build needs its own check), and
4 files that belong to other lanes.

Browser tests: 95 `tests/*.cjs` files (717 tests listed). On main, 88 files that drive only
the frontend pass by themselves (855 tests, no failures). Of the 8 that drive an owner, 5 now run against the Rust
host and owner, and the sixth's two owner subtests run on the Rust host's envelope; 2 were reassigned to lane 1
(G-CJS-2 and G-CJS-3, recorded in `lane-1.md`). One new Node file keeps the frontend source guards that two
Python files held.

**Rust fixed** (behaviour that differed from Python, found by this audit):
- Release metadata holding `NaN`, `Infinity` or another float was refused as "could not be read"; Python says
  "contains unsupported values" (`desktop_update::manifest::bounded_json`).
- A testing launch with `SYLVIA_GM_TEST_FULL_AUDIT=1` did not enable Full Audit (`run.rs`).

**Found on main:** `tests/test_public_fixture_packages.py` (the public-package privacy check) failed, because a
deliberately invalid fixture under `crates/sylvia-app/tests/vectors/` is not a ZIP. The check is now a Rust test
that allows a non-archive only under `tests/vectors/`.

## What part 1 added (PR #579)

- **Vectors** (`crates/sylvia-owner/tests/vectors`): eight controller scenarios (with a held read in both scripted
  transports), RFC 8032 and bounded-JSON manifests, recovery-manifest versions, a failing completion probe, the
  installer Windows cannot start, settings too large to checkpoint, and `small_vectors` (draft limits, the
  engineering-override refusal, the phase tables).
- **Owner sessions:** `update-gates`, `full-audit-launch`, `riichi-edited-with-setting`,
  `riichi-edited-without-setting`, `riichi-retained-010` (profiles from `fixtures/riichi-preinstall/generate.py`).
- **Browser sessions** (`crates/sylvia-compare/browser`, run by `sylvia-compare browse` and `check.sh`):
  `stop-resume-contract`, `webui-private-proxy`, `webui-logout-loss`, `webui-expiry-recovery`,
  `weekend-candidate-local`, `weekend-candidate-private`. `sylvia-compare` gained `run` and `sleep_s` steps. The
  expiry test's fixture route is sylvia-owner's `browser-hooks` feature, which `check.sh` refuses in the shipped
  owner.
- **Rust tests:** `public_packages.rs`, the installer child's environment.
- **Node:** `tests/frontend_source_guards.test.cjs`.

## What part 2 adds

- **Stopping live work (G-STOP):** sessions `builder-stops`, `gm-stops` and `retry-stop`. The stand-in gained
  `[fail-hold]` (fail once, then hold: a manual Retry that runs until Stop).
- **Stream leases (G-LEASE):** sessions `lease-grace` (about three minutes of real timers: Python's 15 s lease and
  30 s grace cannot be shortened from outside) and `start-heartbeat`. Owner sessions gained a `sleep_s` step and the
  stand-in a `[hold-opening]` marker.
- **Update recovery (G-REC):** preparation vectors for the recovery fence in each phase, a changed restored payload,
  an old success receipt, a checkpoint of another storage contract, the recovery start limit and a mixed pair;
  helper vectors for explicit retries from each failed start and a failed retry; `small_vectors` for the recovery
  request bound; session `desktop-update-recovery-mixed`. The harnesses gained `mkdirs`, an ordinary boot without an
  update request, `remember_nonce`, `set_ticket_phase` and `error_receipt` steps. `recovery_service::read_request`
  is now public for its vectors.
- **The WebUI host with a misbehaving owner (G-WEB-2, G-WEB-5, G-CJS-4):** `sylvia-compare` can run as a scripted owner
  that the Rust host starts (answers, refusals, EOF, exits, a reply without an id, hangs). Python's host cannot start
  another owner, so its five browser sessions (`webui-owner-eof`, `webui-owner-replies`, `webui-stop-exit-23`,
  `webui-stop-exited`, `webui-stop-stuck`) check the Rust host against the values of Python's tests, cited in each
  session. `frontend_settings_layout.browser.cjs` takes the host's envelope from `SYLVIA_TEST_HOST_RECEIPT`.
- **Reasoning effort (G-RSN-2, G-RSN-3):** left to the Friday installed-app check, with the reason below.

## What part 4 adds (branch rust/lane-5/test-audit-4)

- **Local diagnostics (G-DIA-1 to -10):** `diagnostics_vectors` (an injected clock; the fault plan's diagnostics
  points; the files a real Python child leaves when it dies), OS-name vectors, and the sessions `startup-failure`
  (`record_stderr`) and `diagnostics-injection` (`must_not_contain`).
- **G-CHK-1:** a committed WAL from an unclean exit, retained byte for byte.
- **G-CDX:** moved to lane 4.

## What part 3 adds

- **The Friday list** as steps on the installed app: provider, steps, expected result for each of the 13 groups.
- **The WebUI host (G-WEB-8 to -13, -17):** sessions `webui-remote-guards`, `webui-upload-aggregate` and
  `webui-remote-capacity` (recorded from Python), and the scripted-owner session `webui-display-snapshot`. The capacity
  session waits about six minutes, so `check.sh` runs it only with `SYLVIA_CHECK_SLOW=1`.
- **The desktop update's fault plan (G-FLT):** sylvia-owner's test-only `fault-plan` feature puts one named check at
  each primitive Python's fault tests monkeypatch (renames, copies, unlinks, receipts, the phase save, free space,
  rollback), a no-op without the feature. The Python generators wrap the same primitives per module
  (`tests/vectors/fault_plan.py`), so both count the same calls. `check.sh` refuses the feature in the shipped graph
  and runs the fault scenarios in their own build (target/faults).
- **Paths (G-PATH, G-CHK-4):** real junctions (symbolic links on Linux) and hard links.

## Reassign

| File | Tests | To | Why |
| --- | --- | --- | --- |
| test_alpha_04_srd_source_authority.py | 1 | lane 1 | SRD 5.2.1 provenance and corpus reproducibility |
| test_bundled_catalog_reuse.py | 1 | lane 1 | bundled library validation (sylvia_gm.application) |
| test_fc07_supply_reconciliation.py | 1 | lane 2 | expedition supplies and inactive weapon sets |
| test_integrated_worker_seams.py | 7 | lane 2 | spell concentration, area shapes, entry damage |

## Python files

### test_desktop_update_lifecycle.py

| Group | Classification | Evidence |
| --- | --- | --- |
| check → available → download → verified, received = total; reopen keeps verified with no replay (test_explicit_check_download_defer_and_restart_never_apply_or_replay, part) | covered | controller_vectors "check, download, verify" (check, wait, stale download, download, wait, download, new, state; `opened` records every URL, so a replay on reopen would show) |
| defer, then reopen keeps `deferred` and makes no request (same test, part) | gap closed (G-CTL-1) | Closed by controller_vectors "defer then reopen" |
| cancel while a download read is in flight keeps the worker reserved (`update_busy` on check), then `cancelled`, no verified artifact (test_cancel_keeps_worker_reserved…) | gap closed (G-CTL-2) | Closed by controller_vectors "cancel while a read is held" (the scripted transport holds a read: update_busy twice, then cancelled) |
| a stale operation id is refused (`stale_operation`) (same test) | covered | "check, download, verify" op `download stale` |
| interrupted receipts: checking/downloading → interrupted, closing/applying/awaiting_restart → recovery_required and check refused; no I/O (test_interrupted_receipt_has_no_automatic_io_or_retry ×5) | gap closed (G-CTL-3) | Closed by controller_vectors "interrupted receipts, the other phases" (checking, applying, awaiting_restart) |
| reopen re-verifies the target instead of trusting stored verified (`wrong_target`) | gap closed (G-CTL-4) | Closed by controller_vectors "reopen on another target" (wrong_target) |
| newest manifest invalid (missing, duplicate, wrong url, unsigned, other version) is an error with no fallback and no artifact request (×5) | covered | update_vectors discovery "manifest asset missing", "manifest asset twice", "manifest asset off site", "manifest signs another version", "manifest unavailable"; manifests "owner version differs"; `opened` shows no artifact URL |
| journal row has only the five safe fields | covered | controller_vectors folder listing records `current.json` contents exactly |
| 100 repeated `current` checks keep a separately retained recovery operation and stay under the retention cap | gap closed (G-CTL-5) | Closed by controller_vectors "repeated current checks keep a retained recovery" (100 checks) |
| 70 empty failed checks prune themselves; `prune_empty_terminal` keeps a cancelled partial and a recovery_required stage; recovery_required blocks check | gap closed (G-CTL-6) | Closed by controller_vectors "failed checks prune themselves; a partial is kept" (70 checks, prune, recovery_required) |
| channels: plain tag flagged prerelease accepted by alpha; plain unflagged = stable skipped; beta skipped; flagged plain signed `stable` → wrong_channel; alpha tag unflagged → invalid_metadata (×4) | covered | discovery "one newer" (plain 0.4.2 flagged), "stable release skipped", "beta skipped", "alpha prerelease tag", "alpha tag not flagged"; manifests "stable channel" |

### test_desktop_update_installed.py

| Group | Classification | Evidence |
| --- | --- | --- |
| registered versions map only the old alpha form (×3) | covered | helper_vectors `versions` (7 incl. the three) via installer_commands_and_registered_versions_match_python |
| prepare, apply with live processes → application_busy, apply, apply again idempotent, journal awaiting_restart; rollback refused when data incompatible, then allowed | covered | helper "installed: prepare, apply, restart, confirm" (apply exited False, apply, apply) and "installed: explicit rollback restores the retained installer" (rollback twice, verify) ; incompatibility: preparation "recovery restores pre-update data" |
| wrong registration (Publisher, InstallLocation, ProductLocation, DisplayVersion, UninstallString, …) rejects before any installer | covered | helper "installed: registration …" ×10 |
| tampered current recovery installer never starts the new installer | covered | helper "installed: a tampered retained installer" |
| failed partial installer keeps phase applying and can be retried; result verified, not exit code | covered | helper "installed: a failed partial installer can be retried" |
| zero exit with incomplete files is installation_incomplete | covered | helper "installed: a zero exit with missing files is not success" |
| added and retired files, unknown user file kept through recovery | covered | helper trees: OLD-ONLY retired, NEW-ONLY added, manual.txt kept; "explicit rollback" scenario records files |
| an attempt reuses authenticated downloads without copying installers; confirmed; second apply refused | gap open (G-INST-2) | helper "installed: prepare, apply, restart, confirm" never confirms; the cleaned stage and a refused second apply after confirmation are not recorded |
| NSIS command line: /S /UPDATE /NS, unquoted last /D=, no /R /NCRC | covered | helper `commands` (12) + installed.rs list2cmdline test |
| recovery manifest accepts only the exact running version (alpha.0, alpha.2, +other → wrong_recovery_version; equal → not_newer) | gap closed (G-UPD-3) | Closed by update_vectors manifests "recovery manifest of an older version", "... of the running version with build metadata" (wrong_recovery_version) |

### test_desktop_update_installed_launch.py

| Group | Classification | Evidence |
| --- | --- | --- |
| refused installer launch (winerror 5, 1223) → installer_unavailable, one attempt, no elevation; command options: verified artifact, no shell, CREATE_NO_WINDOW, cwd, env allow-list, TEMP=TMP | gap closed (G-INST-1) | Closed by helper_vectors installer_launches (not an executable, missing: installer_unavailable once) and helper_vectors.rs the_installer_child_has_only_the_listed_environment |

### test_desktop_update_installed_download.py

| Group | Classification | Evidence |
| --- | --- | --- |
| download fetches the running version's installer first, then the successor; reopen keeps verified with no request | covered | controller "installed keeps the current installer" (opened order, reopen) |
| unusable recovery (wrong recovery version / tampered previous artifact) never downloads the successor | gap closed (G-CTL-7) | Closed by controller_vectors "installed: the running version's installer is tampered" (artifact_mismatch) |
| reopen re-verifies the retained installer → artifact_mismatch, no request, bytes kept | covered | controller "installed keeps the current installer" (write previous-installer "00", new) |

### test_desktop_update_installed_preservation.py

| Group | Classification | Evidence |
| --- | --- | --- |
| partial installer retry, compatible rollback keep newer data and drafts | gap closed (G-FLT) | Closed by helper_vectors "installed fault: a partial installer retried, then a compatible rollback keeps newer data" |
| incompatible restore needs a choice; failed restore publication and its retry keep latest drafts and data; no old installer before compatible data | gap closed (G-FLT-1) | Closed by helper_vectors "installed fault: a failed data restore never runs the old installer, then retries" (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults): a locked settings publication) |
| registration change after partial apply cannot retarget the retry (×3) | gap closed (G-FLT-2) | Closed by helper_vectors "installed fault: <field> changed after a partial apply cannot retarget the retry" for InstallLocation, ProductLocation and UninstallString |
| orchestrator never runs the old installer after a failed data restore | gap closed (G-FLT-3) | Closed by helper_vectors "installed fault: a failed data restore never runs the old installer, then retries" (no installer runs before the restore succeeds; the old one once after) |

### test_desktop_update_installed_retirement.py

| Group | Classification | Evidence |
| --- | --- | --- |
| retirement and rollback copy across volumes (EXDEV), never rename | gap closed (G-FLT-4) | Closed by helper_vectors "installed fault: retirement and rollback across volumes" (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults): EXDEV) |
| retained copy made, source unlink fails → retry without reinstall | gap closed (G-FLT-5) | Closed by helper_vectors "installed fault: the source unlink fails once after the retained copy" (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults)) |
| post-copy manual change / live process → application_changed / application_busy (×2) | gap closed (G-FLT-6) | Closed by helper_vectors "installed fault: the source changes right after the verified copy" (the fault plan's after-write; application_changed). The live-process half is G-FLT-26 |
| existing retained manual file → staging_exists, kept | gap closed (G-FLT-7) | Closed by helper_vectors "installed fault: an existing retained manual file is kept" (staging_exists) |
| recovery volume space checked before retirement copy → disk_full | gap closed (G-FLT-8) | Closed by helper_vectors "installed fault: no recovery space before the retirement copy" (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults): free space 0; disk_full) |
| interrupted retirement copy keeps source, retries | gap closed (G-FLT-9) | Closed by helper_vectors "installed fault: the retirement copy is interrupted once" (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults): a partial copy) |
| a process starting right after the verified copy (application_busy) | gap open (G-FLT-26) | split from G-FLT-6: the process check must change at the same call on both sides; the vector harness answers it with one value per step |

### test_desktop_update_manifest.py

| Group | Classification | Evidence |
| --- | --- | --- |
| SemVer precedence, build metadata equality, invalid versions, plain after alpha | covered | update_vectors versions (45), version_order (676) |
| oversized portable marker rejected before download | covered | manifests "portable marker too large" |
| protocol fixture keeps target, distribution, notes, signed bytes, artifact hash (×2) | covered | manifests "valid portable", "valid installed" |
| ineligible identity | covered | manifests "same version", "older version", "minimum above current", "owner version differs", "wrong target" |
| plain version on the declared channel; channel/prerelease must match (×3) | covered | manifests "newer alpha prerelease", "newer beta prerelease", "stable channel"; discovery "one newer" |
| wrong origin / redirect target | covered | release_url (2073), redirects, final_location |
| encoded official asset names | covered | urlsplit, unquote, release_url |
| payload paths cannot escape or replace data | covered | payload_path (557) |
| required components, marker and case aliases | covered | manifests "required file missing", "marker missing", "duplicate file path by case" |
| download lengths bounded (×5) | covered | manifests "artifact size zero", "artifact size over limit", "big integer size", file size cases |
| invalid metadata bounded: duplicate key, NaN, many objects, deep nesting (×4) | gap closed (G-UPD-1) | Closed by update_vectors manifests "NaN value", "trailing objects", "deep list nesting", "over the manifest limit"; **Rust fixed** (NaN and floats were refused with the wrong message) |
| missing trust fails closed | covered | controller service "no trusted key"; desktop-update session |
| RFC 8032 public vector and tamper rejection | gap closed (G-UPD-2) | Closed by update_vectors signatures "RFC 8032 test 1" and two tamperings |

### test_desktop_update_payload.py

| Group | Classification | Evidence |
| --- | --- | --- |
| exact signed inventory prepares only a separate tree | covered | preparation "archive: complete", "archive: stored members" |
| unsafe or changed archive never touches live | covered | preparation archive scenarios (outside inventory, missing, unsafe path, directory, symlink, size, hash, corrupt, not a ZIP, other marker) |
| swapped download rejected again at prepare | covered | preparation "tampered download" |
| previous prepared tree not overwritten → staging_exists | gap open (G-PREP-1) |  |

### test_desktop_update_path_safety.py

| Group | Classification | Evidence |
| --- | --- | --- |
| mkdir checks the closest existing ancestor (alias) → unsafe_staging | gap closed (G-PATH-1) | Closed by small_vectors path_safety (ensure_directory through a real junction, a symbolic link on Linux: unsafe_staging, nothing created outside) |
| copy never creates a directory through an existing alias | gap closed (G-PATH-2) | Closed by small_vectors path_safety (the payload copy through the alias: unsafe_staging) |
| apply rejects an added file whose parent is an alias | gap closed (G-PATH-3) | Closed by preparation_vectors "fault: an added file under an aliased parent is refused" (a real junction; unsafe_staging) |
| nested owned paths created, relative refused | gap closed (G-PATH-4) | Closed by small_vectors path_safety (a nested owned folder twice; a relative path refused) |

### test_desktop_update_prepare_service.py

| Group | Classification | Evidence |
| --- | --- | --- |
| async prepare keeps the checkpoint; deferral releases only its reservation | covered | controller "prepare, defer, prepare, arm shutdown"; service "restore, check and download" |
| checkpoint failure releases the reservation; retry takes a fresh attempt | covered | controller "preparation fails" |
| busy while an admitted checkpoint runs; abort and shutdown wait for it | gap open (G-CTL-8) | needs a held checkpoint |
| source launch / changed native context never acquire install capability | covered | controller launch (20); desktop-update session changed_update_context |
| handoff returns only bound helper identity; changed helper refused | covered | service handoff; preparation "retained helper changed" |
| native shutdown armed before release, once | covered | controller "prepare, defer, prepare, arm shutdown" |

### test_desktop_update_processes.py

| Group | Classification | Evidence |
| --- | --- | --- |
| both held instances must exit; handles close once; stale barrier | covered | helper barriers (10) |
| wrong or reused pid → process_identity_mismatch (×2) | covered | helper barriers |
| second mismatch releases only the first verified duplicate | covered | helper barriers |
| malformed receipts make no native query | covered | helper receipts (14) |
| completion probe failure is not exit (process_wait_failed) | gap closed (G-PROC-1) | Closed by helper_vectors barriers (a failing completion probe: process_wait_failed, handles closed once) |
| real Windows duplicates of two children | covered | windows.rs a_process_handle_is_verified_adopted_and_waited_on |

### test_desktop_update_replacement.py

| Group | Classification | Evidence |
| --- | --- | --- |
| retention then apply idempotent; data and other copy untouched | covered | preparation "prepare, apply, restart and confirm" |
| lost apply acknowledgement after 0/1/3/9 files (×4) | gap closed (G-FLT-10) | Closed by preparation_vectors "fault: apply acknowledgement lost after 0/1/3/9 files, then resumed" (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults)) |
| process barrier blocks every live mutation | covered | preparation "apply while processes run" |
| external change during interrupted apply never overwritten | covered | preparation "an apply resumed after an interruption", "live copy changed by hand" |
| changed backup never used for rollback | gap closed (G-FLT-11) | Closed by preparation_vectors "fault: changed backup refused for rollback" (application_changed) |
| rollback needs data compatibility, keeps progress | covered | preparation "recovery restores pre-update data", "recovery keeps current data" |
| unknown new destination rejected (unowned_file) | covered | preparation "an unowned file in the way" |
| mixed rollback at each partial boundary (×8) | gap closed (G-FLT-12) | Closed by preparation_vectors "fault: mixed rollback, ..." from prepared, each new-only and old-only boundary, and complete (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults)) |
| partial new-only rollback resumes | gap closed (G-FLT-13) | Closed by preparation_vectors "fault: new-only rollback interrupted after retaining a file" (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults)) |
| missing or changed new-only identity (×3) | gap closed (G-FLT-14) | Closed by preparation_vectors "fault: new-only file missing from the live copy / missing from / changed in the staged copy" |

### test_desktop_update_restart.py

| Group | Classification | Evidence |
| --- | --- | --- |
| launch once, exact acknowledgement, database unchanged | covered | preparation "prepare, apply, restart and confirm" |
| mismatched restart writes no success receipt | covered | preparation "wrong owner identity", authorize refusals |
| pending intent is not a successful startup | covered | preparation "confirm before the restart acknowledged" |
| launch receipt write failure never replays the launch | gap closed (G-FLT-15) | Closed by preparation_vectors "fault: a lost launch receipt never replays the launch" (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults): journal_failed; restart_already_attempted, then the acknowledgement reconciles) |
| copied data root or other app directory is not the selected copy | gap open (G-RST-1) | no vector restarts from a copied data folder or another app folder |

### test_desktop_update_service.py

| Group | Classification | Evidence |
| --- | --- | --- |
| recovery initialisation off the owner lane, no automatic check | gap open (G-CTL-9) | service "restore, check and download"; held timing not recorded |
| close during initialisation → updater_closed | gap open (G-CTL-9) |  |
| recovery worker failure visible, no retry | covered | service "restore error is retried by check" |
| worker start failure → worker_unavailable | gap closed (G-CTL-10) | Closed by controller_vectors "the worker cannot start" (worker_unavailable) |
| unconfigured trust: no network or files | covered | service "no trusted key"; desktop-update session |
| renderer cannot choose authority inputs | covered | desktop-update session invalid_update_request |
| mismatched/changed native context | covered | desktop-update session wrong_component_version ×6, changed_update_context |
| real owner routes update status without provider or files | covered | desktop-update session |
| unusable launch context keeps ordinary startup | covered | desktop-update-recovery session |
| late boot recovery projection cannot overwrite completed startup | gap open (G-CTL-11) | timing |

### test_desktop_update_startup.py

| Group | Classification | Evidence |
| --- | --- | --- |
| authorization read-only; success waits for usable-app confirmation | covered | preparation "the updated owner authorizes and confirms its start" |
| new storage contract checks old checkpoint, refuses old rollback | covered | preparation_vectors recovery scenarios (restore_choice_required on an incompatible storage contract) |
| wrong restart never opens or changes the database | covered | desktop-update session startup refusals; preparation authorize refusals |
| ordinary pending start refused before owner acquisition | covered | desktop-update session |
| new profile needs no updater files | covered | startup session |
| retained checkpoint contract cannot change after preparation | covered | preparation "prepared binding changed", "checkpoint database changed" |
| owner refuses new work until native confirmation; no replay | gap open (G-STA-1) | update_startup_unconfirmed is in run.rs but no session or vector reaches it (it needs an authorized update restart) |

### test_desktop_update_states.py

| Group | Classification | Evidence |
| --- | --- | --- |
| exact 20 persistent phases, empty terminal set | gap closed (G-STO-1) | Closed by small_vectors phases (persistent set, empty terminal set, every allowed move) |
| phase writes have one owner (AST over Python source) | n/a | Python code-structure guard |

### test_desktop_update_storage.py

| Group | Classification | Evidence |
| --- | --- | --- |
| recovery ack temporary name stays under MAX_PATH | gap open (G-STO-2) | the receipt's temporary name length is not checked in Rust |

### test_desktop_update_transport.py

| Group | Classification | Evidence |
| --- | --- | --- |
| only complete matching download published; truthful progress | covered | downloads "complete", "complete without length" |
| failed or cancelled download never apply input (×5) | covered | downloads cancel, short, long, tampered, length differs |
| previous partial never overwritten | covered | downloads "partial exists" |
| disk full during download | gap open (G-FLT-16) |  |
| no arbitrary URL capability; unsafe redirects; CDN redirect without credentials | covered | official_request, redirects, final_location |
| metadata limit without length | covered | metadata "body over limit" |
| cancellation interrupts a real buffered trickle; connection bound to cancel scope | gap open (G-TR-1) |  |
| certificate and hostname verification kept | gap open (G-TR-2) |  |

### test_desktop_update_signer.py

| Group | Classification | Evidence |
| --- | --- | --- |
| signer CLI | n/a | scripts/sign_desktop_update.py is maintainer release tooling, stays Python, not shipped |

### test_desktop_update_owner_gate.py

| Group | Classification | Evidence |
| --- | --- | --- |
| reservation refused while GM or Builder work is live (update_busy) | gap closed (G-GATE-1) | Closed by session update-gates (live GM work: update_busy; reserved: a new turn refused, reads refused, drafts read; abort and the next turn). Builder live work is not in it: see G-STOP-1 |
| stale abort cannot release another reservation | covered | desktop-update session stale_update_operation |
| late work cannot overtake a reserved restart | gap closed (G-GATE-1) | Closed by session update-gates (live GM work: update_busy; reserved: a new turn refused, reads refused, drafts read; abort and the next turn). Builder live work is not in it: see G-STOP-1 |
| reserved owner rejects writes before dispatch | gap closed (G-GATE-1) | Closed by session update-gates (live GM work: update_busy; reserved: a new turn refused, reads refused, drafts read; abort and the next turn). Builder live work is not in it: see G-STOP-1 |
| reserve, abort, stale shutdown leave owner usable | covered | desktop-update session |
| worker admitted before lease publication; admitted projection finishes first | gap open (G-GATE-2) | timing |
| reserved shutdown exits normally | covered | desktop-update session |

### test_desktop_update_drafts.py

| Group | Classification | Evidence |
| --- | --- | --- |
| save, reopen, independent data roots keep exact fields | covered | local-services session (desktop drafts saved, loaded); drafts.rs validates_like_python |
| update view is bounded, unsent fields kept | covered | drafts.rs validates_like_python (update_view refusals) |
| invalid snapshot keeps prior bytes (×n) | covered | drafts.rs validates_like_python; local-services "desktop drafts (refused …)" |
| incompatible or duplicate-key file retained | gap open (G-DRF-2) | DraftStore load of an incompatible or duplicate-key file is not recorded |
| total and session limits (draft_limit) keep existing drafts | gap closed (G-DRF-1) | Closed by small_vectors drafts (draft_limit at nine full sessions, every per-field limit) |
| failed write keeps the previous snapshot | gap closed (G-FLT-17) | Closed by small_vectors draft_write_fault (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults): journal_failed; the previous snapshot is loaded) |
| real owner round trip | covered | local-services session |

### test_desktop_update_helper_pipe.py

| Group | Classification | Evidence |
| --- | --- | --- |
| closed parent pipe keeps the handled helper exit (2) | gap open (G-HLP-1) |  |
| sharing (32) and lock (33) violations offer the lock remedy; message never raw | covered | helper failures "sharing violation", "lock violation" (helper_failures_report_python_codes) |
| access denial not mislabeled as a lock | covered | helper failures "access denied" |
| a really locked application file gives the actionable error and retry (Windows) | gap open (G-HLP-2) | no real lock in Rust tests |

### test_desktop_update_identity.py

| Group | Classification | Evidence |
| --- | --- | --- |
| identity entry prints only public metadata, no owner start; extra parameters exit 2 | covered | owner_update_modes.rs the_identity_mode_reports_only_public_metadata, either_mode_with_an_extra_argument_exits_2_silently |

### test_desktop_update_crash_recovery.py

| Group | Classification | Evidence |
| --- | --- | --- |
| a fresh process recovers after an abrupt exit at each publication point (×n) | gap closed (G-FLT-18) | Closed by preparation_vectors "fault: apply|rollback interrupted at ..., then resumed" for the test's ten publication points (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults); the journal phase left matches each). A failure at the point stands in for the test's killed child process (os._exit), which a vector cannot do |

### test_desktop_update_recovery_phase_gap.py

| Group | Classification | Evidence |
| --- | --- | --- |
| a failed phase save needs fresh reviewed intent and a full retry acknowledgement | gap closed (G-FLT-19) | Closed by helper_vectors "portable: a failed phase save before the recovery restart" for both choices (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults): disk_full at the rollback_awaiting_restart save) |

### test_desktop_update_progress.py

| Group | Classification | Evidence |
| --- | --- | --- |
| status window closes after success, no percentage | covered | progress.rs the_window_closes_after_success_and_shows_no_percentage; progress_dialog.rs |
| error stays until acknowledged, never raw | covered | progress.rs an_error_stays_until_acknowledged_and_never_shows_raw_errors |
| failed dialog creation / lost window refuse later stages | covered | progress.rs a_window_that_never_opens_refuses_and_a_lost_window_refuses_stages |
| task dialog packing, callback, timer, own-window close | covered | progress.rs the_dialog_callback_keeps_to_its_own_window_and_close_rules; windows.rs panic test |
| missing presentation never acknowledges readiness or applies | gap open (G-HLP-3) | helper main scenarios have no progress-unavailable case |
| post-commit error durable; handles released before error UI | covered | helper "main: a failure after the commit is durable" |

### test_desktop_update_checkpoint.py

| Group | Classification | Evidence |
| --- | --- | --- |
| active work rejects before backup or staging (application_busy) | covered | preparation "busy before preparing", "work starts during the checkpoint" |
| coherent backup; settings private; receipt has no story or credential | covered | preparation "prepare, apply, restart and confirm" (listing hashes; config.yaml in tree) |
| compatible schema keeps progress; new storage contract needs a choice | covered | preparation "recovery restores pre-update data", "recovery keeps current data" |
| incompatible restore keeps post-checkpoint data, idempotent | covered | preparation "recovery restores pre-update data" |
| interrupted restore resumes its saved phases | gap closed (G-FLT-20) | Closed by preparation_vectors "fault: interrupted restore resumes its saved phases" (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults)) |
| manual settings during an interrupted restore never overwritten (checkpoint_changed) | gap closed (G-FLT-21) | Closed by preparation_vectors "fault: settings changed by hand during an interrupted restore are kept" (checkpoint_changed) |
| committed WAL from an unclean exit retained before restore | gap closed (G-CHK-1) | Closed by preparation_vectors "fault: a committed WAL from an unclean exit is retained before the restore" (the files a real WAL-mode writer leaves when it exits without closing; retained byte for byte) |
| live owner lock refuses restore even if the caller claims exit | gap open (G-ADM-1) | the helper lock is recorded (helper "a second helper cannot overtake"); the owner's own lock is not |
| tampered checkpoint never a restore source (invalid_checkpoint) | covered | preparation "checkpoint database changed" |
| oversized settings rejected before reading (checkpoint_limit) | gap closed (G-CHK-2) | Closed by preparation_vectors "settings too large to checkpoint" (checkpoint_limit) |
| reparse-point database rejected before open (unsafe_checkpoint) | gap open (G-CHK-3) | untested in Rust |
| aliased restore lock cannot append to another file (unsafe_data_lock) | gap closed (G-CHK-4) | Closed by preparation_vectors "fault: an aliased data ownership lock refuses apply / refuses a restore" (a real hard link; unsafe_data_lock) |

### test_desktop_update_helper.py

| Group | Classification | Evidence |
| --- | --- | --- |
| helper waits for original processes, launches the exact copy once | covered | helper "portable: helper waits, applies, restarts once and reconciles", "installed: helper applies and restarts once" |
| failed start keeps the checkpoint, no relaunch | covered | helper "portable: a failed start keeps the checkpoint and never relaunches" |
| owner version mismatch prevents launch | covered | helper "portable: a wrong owner identity prevents the launch" |
| unarmed helper changes nothing | covered | helper "portable: an unarmed helper changes nothing" |
| second helper cannot overtake | covered | helper "portable: a second helper cannot overtake" |
| unconfigured helper reads no input | covered | helper "main: trust is not configured"; owner_update_modes the_helper_without_a_request_refuses_without_owner_or_database (with no trusted key) |
| bounded input and untrusted fields rejected before native access | covered | helper "main: refusals before any native access" |
| real entry refuses an unconfigured helper without owner or database | covered | owner_update_modes.rs the_helper_without_a_request_refuses_without_owner_or_database (with no trusted key; with the release key it refuses the missing request) |
| child environment uses the PyInstaller reset | n/a | PyInstaller-only (ledger: runtime.rs has no counterpart) |
| engineering override rejected before apply (unsupported_launch_override) | gap closed (G-HLP-4) | Closed by small_vectors child_environment (unsupported_launch_override for each override) |

### test_updater_move_observer.py

| Group | Classification | Evidence |
| --- | --- | --- |
| the move observer helper (tests/desktop_update_move_checks.py) | n/a | tests a Python test helper; Rust checks its moves inside preparation_moves_like_python, the_controller_moves_like_python |

### test_webui_delivery_boundaries.py

| Group | Classification | Evidence |
| --- | --- | --- |
| browser snapshot exposes metadata without raw game state | gap closed (G-WEB-12) | Closed by browser session webui-display-snapshot (scripted owner: the host passes on only the campaign metadata of a full snapshot, and asks the owner once) |
| cancelled launch reaps the spawned child | gap open (G-WEB-1) |  |
| download handles keep the exact export bytes | covered | webui-exports session (downloaded twice, same identity again) |

### test_webui_owner_outcomes.py

| Group | Classification | Evidence |
| --- | --- | --- |
| dispatched save then owner EOF → outcome_unknown (×2) | gap closed (G-WEB-2) | Closed by browser sessions with the scripted owner (Rust host; Python's values): webui-owner-eof (a dispatched save then EOF is outcome_unknown, replayed, conflicting on other params, the owner got it once; a later request refused as stopped with nothing written) and webui-owner-replies (a reply without an id is outcome_unknown, the next request succeeds) |
| waiting request not dispatched after the reader disconnects | gap open (G-WEB-14) | a request already waiting for the pipe when the reader ends is a race inside the host; a request sent after it is refused unwritten (webui-owner-eof) |
| drain failure after write → outcome_unknown | gap open (G-WEB-15) | needs an owner that closes its input but keeps its output open, which the scripted owner cannot do without unsafe code or a lingering process; planned with the G-FLT fault plan |
| pre-dispatch refusals definite without writes (request_too_large, stopped) | gap closed (G-WEB-2) | Closed by browser sessions with the scripted owner (Rust host; Python's values): webui-owner-eof (a dispatched save then EOF is outcome_unknown, replayed, conflicting on other params, the owner got it once; a later request refused as stopped with nothing written) and webui-owner-replies (a reply without an id is outcome_unknown, the next request succeeds) |
| explicit owner refusal keeps command_rejected | covered | webui-guard POST 400 owner refusals |
| reply without request id → outcome_unknown, next request succeeds | gap closed (G-WEB-2) | Closed by browser sessions with the scripted owner (Rust host; Python's values): webui-owner-eof (a dispatched save then EOF is outcome_unknown, replayed, conflicting on other params, the owner got it once; a later request refused as stopped with nothing written) and webui-owner-replies (a reply without an id is outcome_unknown, the next request succeeds) |

### test_webui_packaging.py

| Group | Classification | Evidence |
| --- | --- | --- |
| packaged entry routes --webui to the CLI | gap open (G-REL-1) | Rust desktop CLI help; check |
| host starts the supported owner entry (×2) | covered | every webui session starts the Rust host, which starts the Rust owner |
| frozen host uses the bundled frontend | gap open (G-REL-1) | Rust release payload |
| WebUI assets explicit, unlisted siblings excluded | gap open (G-REL-1) | Rust release payload |

### test_webui_private_proxy.py

| Group | Classification | Evidence |
| --- | --- | --- |
| private route requires sign-in even on the backend directly | covered | webui-remote (sign-in page for unauthenticated navigation) |
| wrong Host/Origin/cross-site rejected, no cookie (×n) | gap closed (G-WEB-8) | Closed by session webui-remote-guards (private mode: a wrong Host, four wrong Origins, a missing Origin or control header and cross-site or same-site requests, each on sign-in, sign-out, commands, Stop and uploads: 403 and no cookie) |
| forwarded headers and loopback cookie cannot bypass | gap closed (G-WEB-9) | Closed by session webui-remote-guards (Forwarded, X-Forwarded-*, Tailscale-User-Login and a loopback cookie: refused with the remote or loopback Host; cross-site navigation gets the sign-in page without a cookie; iframe loads refused; duplicate Host or Origin refused) |
| sign-out, expiry, session capacity | gap closed (G-WEB-10) | Closed by session webui-remote-guards (two sign-ins, one signed out: its cookie refused, the other still served) and browser session webui-expiry-recovery (expiry). Session capacity is G-WEB-17 |
| login body budget 413; attempt budget ignores forwarded IPs (429, Retry-After 60) | gap closed (G-WEB-11) | Closed by session webui-remote-guards (an oversized sign-in body 413; malformed and wrong keys 401; the sixth attempt 429 although it carries another X-Forwarded-For; a sign-in a minute later works) |
| parallel login requests share the budget | gap open (G-WEB-3) |  |
| CLI rejects incomplete remote configuration (exit 2) | gap open (G-WEB-4) |  |
| empty remote origin cannot select local mode | gap open (G-WEB-4) |  |
| non-canonical or non-private origins | covered | webui/mod.rs remote_origins_follow_pythons_rules |
| selected key file and fixed loopback port | gap open (G-WEB-4) |  |
| real-owner browser layouts (three .cjs) | gap closed (G-CJS-1) | Closed by browser sessions stop-resume-contract, webui-private-proxy, webui-logout-loss, webui-expiry-recovery (Rust host; the expiry route is the never-shipped browser-hooks feature) |
| 32 private sessions at once refuse a 33rd sign-in (429) | gap closed (G-WEB-17) | Closed by session webui-remote-capacity (32 real private sign-ins, then a 33rd refused with 429; about six minutes, so check.sh runs it only with SYLVIA_CHECK_SLOW=1) |

### test_webui_shutdown.py

| Group | Classification | Evidence |
| --- | --- | --- |
| Stop needs a clean exit and replays its result (×n) | gap closed (G-WEB-5) | Closed by browser sessions webui-owner-replies (a clean Stop, replayed), webui-stop-exit-23 and webui-stop-exited (closed, not clean, with Python's text; the host ends with its owner), webui-stop-stuck (closing, for every Stop while the owner is still there) and the host test `webui_stop` |
| cleanup releases receipts and downloads after an abnormal exit | gap open (G-WEB-16) | the host's own clean-up of pending receipts and its download folder is not observable from outside; webui-stop-exited covers the abnormal exit itself |

### test_webui_upload_bounds.py

| Group | Classification | Evidence |
| --- | --- | --- |
| oversized params stop at the field bound (×2) | covered | webui-guard upload size limits (whole and chunked) |
| limit-sized params upload and clean up | covered | webui-guard, webui-package-upload |
| params after a file count toward the aggregate | gap closed (G-WEB-13) | Closed by session webui-upload-aggregate (params after a file take a Builder upload over its 48 MiB bound: 413 before the owner is asked, no upload folder left; params first the same). At the real bound the host's whole-request limit trips first, as in Python; the field-by-field count is the same bound |
| cancelled handler keeps uploaded bytes until the owner finishes | gap open (G-WEB-6) |  |

### test_local_diagnostics.py

| Group | Classification | Evidence |
| --- | --- | --- |
| allowlist excludes content, nested objects, paths, fake error names | covered | diagnostics.rs projection_keeps_only_fixed_categories; local-services |
| report is an exact frozen snapshot; cancel invalidates | covered | local-services (preview, cancel, save) |
| client faults only fixed categories | covered | local-services renderer faults; diagnostics.rs reports_and_faults_check_their_inputs_with_pythons_messages |
| failed save keeps preview, omits OS error text | gap closed (G-DIA-1) | Closed by diagnostics_vectors "a failed save keeps the preview and omits the OS error" (the fault plan: diagnostics.replace) |
| repeat counts, ranges, rotation, expiry, owned files only | gap closed (G-DIA-2) | Closed by diagnostics_vectors "repeat counts, ranges, rotation and expiry" (an injected clock; 20,001 repeats, 2,000 rotations, expiry; other files untouched) |
| disk full and stalled writer never block capture | gap closed (G-DIA-3) | Closed by diagnostics_vectors "a failing writer never blocks capture" (the fault plan: diagnostics.write; storage unavailable, 10,000 captures kept). The stalled-writer timing is not recorded |
| interrupt during atomic replace keeps the committed snapshot | gap closed (G-DIA-4) | Closed by diagnostics_vectors "an interrupted atomic replace keeps the committed snapshot" (the files a real Python child leaves when it exits at the replace) |
| abrupt process death categorised on restart (owner_interrupted) | gap closed (G-DIA-8) | Closed by diagnostics_vectors "an abrupt death is categorised on restart" (the files a real Python child leaves when it dies after its first write; owner_interrupted) |
| writer start failure keeps bounded memory diagnostics | gap closed (G-DIA-5) | Closed by diagnostics_vectors "a writer that cannot start keeps memory diagnostics" (the fault plan: diagnostics.writer_start) |
| legacy, oversize, partial, unapproved fields never in reports | gap closed (G-DIA-6) | Closed by diagnostics_vectors "legacy, oversize, partial and unapproved fields never enter reports" |
| platform names the OS from a fixed set (×n); this machine | gap closed (G-DIA-7) | Closed by small_vectors os_names (Python's _platform() for each sys.platform beside Rust's os_name(target_os)) and this machine's name |

### test_local_diagnostics_owner.py

| Group | Classification | Evidence |
| --- | --- | --- |
| owner errors, reports and tool rejections exclude injected content | gap closed (G-DIA-10) | Closed by session diagnostics-injection (must_not_contain: the private string and the work folder's path are absent from stderr and every kept file). The test's injected internal error needs a monkeypatched dispatch and is not recorded |
| unexpected startup failure prints only "Sylvia GM owner startup failed" | gap closed (G-DIA-9) | Closed by session startup-failure (record_stderr: exit code 2 and only "Sylvia GM owner startup failed") |

### test_command_registry.py

| Group | Classification | Evidence |
| --- | --- | --- |
| exact protocol sets (117 dispatch, WebUI set) | covered | table.rs table_matches_the_snapshot_registry (125 incl. run-loop, 100 webui, 116 diagnostics) |
| unknown or adapter-only command keeps the protocol error | covered | tests/protocol.rs (unknown method), webui-guard host-only commands |
| frozen owner collects every dynamic topic (PyInstaller hidden imports) | n/a | PyInstaller packaging; Rust dispatch is static |

### test_pes82_chatgpt_connection.py

| Group | Classification | Evidence |
| --- | --- | --- |
| child environment excludes other logins (CODEX_HOME, no private vars) | covered | sylvia-provider runtime_vectors.json (the Codex child environment, CODEX_HOME) |
| RPC denies unsolicited host commands | gap, moved to lane 4 (G-CDX-1) | codex_rpc.rs denies them; no vector sends one; moved to lane 4 by the manager (deterministic at provider level with its codex_rpc test gate) |
| RPC errors do not expose server text | covered | chatgpt_vectors accounts "runtime-rejects" (the runtime's "no" is not passed on; Python's sentence is) |
| boot/initialize observer spans; observer failure does not change the connection | gap, moved to lane 4 (G-CDX-3) | no vector records the spans or a failing observer; moved to lane 4 by the manager (deterministic at provider level with its codex_rpc test gate) |
| cancel pending RPC collects the child | gap, moved to lane 4 (G-CDX-4) | moved to lane 4 by the manager (deterministic at provider level with its codex_rpc test gate) |
| timed-out connection restarts without stale responses | gap, moved to lane 4 (G-CDX-2) | the timeout message exists in codex_rpc.rs; no vector times a connection out; moved to lane 4 by the manager (deterministic at provider level with its codex_rpc test gate) |
| managed login status and logout exclude tokens | covered | chatgpt_vectors accounts "status-signed-in", "login-completes", "logout" |
| model list explains unsupported capabilities | covered | chatgpt_vectors facts and settings "models" (the text-input reason) |
| model discovery keeps native efforts | covered | chatgpt_vectors (supported_reasoning_efforts and default_reasoning_effort on each model) |
| invalid sign-in links cancel only our login | covered | accounts "login-http-link", "login-other-host", "login-user-info", "login-port", "login-bad-port" |
| failed login exposes no error, cancels no one else | covered | accounts "login-pending-then-fails", "completion-for-another-login" |
| API-key account is not a subscription connection | covered | chatgpt_vectors accounts "status-odd-account" (an apiKey account is not signed in) and "models-signed-out" (Sign in, no model/list) |

### test_desktop_update_atomic_admission.py

| Group | Classification | Evidence |
| --- | --- | --- |
| the real authority owner's lock excludes apply, restore and rollback (OwnerConflict) | gap open (G-ADM-1) | no vector holds the owner lock |
| before-migration validation holds the owner lock and releases it on rejection (stale_restart) | gap open (G-ADM-2) |  |
| the owner revalidates the selection before migration (update_recovery_required), data unchanged (×2) | gap open (G-ADM-2) | the refusal: desktop-update session (an interrupted update refused before data opens); the selection changing after the first check is a race not recorded |

### test_desktop_update_preparation.py

| Group | Classification | Evidence |
| --- | --- | --- |
| prepare, barrier, apply, restart, confirmation compose; saved data untouched | covered | preparation "prepare, apply, restart and confirm", "apply while processes run" |
| failed attempt (backup OSError) retries with a fresh checkpoint and fences the old attempt | gap closed (G-FLT-22) | Closed by preparation_vectors "fault: a failed backup is retried as a fresh attempt" (the old attempt then stale_attempt) |
| busy preparation or wrong owner identity never changes the live copy | covered | preparation "busy before preparing", "wrong owner identity" |
| aliased data ownership lock cannot write another file (unsafe_data_lock) | gap closed (G-CHK-4) | Closed by preparation_vectors "fault: an aliased data ownership lock refuses apply / refuses a restore" (a real hard link; unsafe_data_lock) |
| prepared helper is the retained old owner and cannot be swapped | covered | preparation "retained helper changed" |

### test_desktop_update_recovery.py

| Group | Classification | Evidence |
| --- | --- | --- |
| compatible rollback keeps progress and confirms a separate exact restart | covered | preparation "recovery keeps current data", "recovery restart retried" |
| incompatible data needs an explicit restore; post-checkpoint bytes retained (×2) | covered | preparation "recovery restores pre-update data" |
| one data lock spans restore and application rollback | gap open (G-ADM-1) |  |
| restore, then a binary rollback failure, retries the same choice | gap closed (G-FLT-23) | Closed by preparation_vectors "fault: a binary rollback failure after the data restore retries the same choice" (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults): changed_recovery_choice for another choice) |
| inspection resumes after retaining the database at each boundary (×3) | gap closed (G-FLT-24) | Closed by preparation_vectors "fault: recovery resumes after an exit with the database retained / the settings retained / the database published" (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults)) |
| pre-apply recovery and a busy owner never discard data | covered | preparation "recovery before apply"; helper recovery with live processes |
| an ambiguous recovery launch never repeats | covered | preparation "recovery restart retried" |
| ordinary boot fenced before migration in every recovery phase (×n) | gap closed (G-REC-2) | Closed by preparation_vectors "an ordinary boot is fenced while ..." for rolling_back, rollback_ready and rollback_awaiting_restart (update_recovery_required, data unchanged) |
| a changed restored payload cannot acknowledge or start the owner | gap closed (G-REC-3) | Closed by preparation_vectors "a changed restored payload cannot acknowledge or start" (application_changed; the ticket stays launched, no receipt) |
| an old success receipt cannot reverse an explicit recovery decision | gap closed (G-REC-4) | Closed by preparation_vectors "an old success receipt cannot reverse a recovery decision" (confirm, apply and recovery confirm: invalid_phase; rollback_ready kept) |

### test_desktop_update_recovery_service.py

| Group | Classification | Evidence |
| --- | --- | --- |
| explicit status read-only; unqualified recovery cannot execute (recovery_unavailable) | covered | desktop-update-recovery session (no trusted key) |
| extra renderer inputs rejected before reading retained files | covered | desktop-update-recovery session request checks |
| qualified handoff returns only exact retained helper metadata | covered | preparation_vectors recovery service scenarios (the handoff with its restart_nonce) |
| a newer recovery reader cannot apply an old checkpoint without its old helper | gap closed (G-REC-5) | Closed by preparation_vectors "a checkpoint of another storage contract needs its own helper" (wrong_recovery_helper, phase kept). The mirror of Python's test: Rust's contract is a constant, so the checkpoint carries the other contract (2), written by the generator with Python's contract raised; the copied folder's identity also changes, which the other reads report |
| a wrong running release gains no recovery capability (wrong_recovery_app) | covered | preparation "recovery service for another app version" |
| the real owner uses the recovery-only pipe without authority, migration or provider (×3 pairs) | gap closed (G-REC-7) | Closed by session desktop-update-recovery-mixed (desktop contexts 0.4.2 and 0.4.0 beside the owner: recovery only, ordinary and Builder methods refused, data unchanged) and preparation_vectors "recovery service for a mixed pair" (can_recover false) |
| a mixed pair is read-only recovery | gap closed (G-REC-7) | Closed by session desktop-update-recovery-mixed (desktop contexts 0.4.2 and 0.4.0 beside the owner: recovery only, ordinary and Builder methods refused, data unchanged) and preparation_vectors "recovery service for a mixed pair" (can_recover false) |
| recovery request size bounded before JSON decode | gap closed (G-REC-11) | Closed by small_vectors recovery_reads (64 KiB with its newline accepted; one byte over, the test's line and no newline refused before decoding) |

### test_desktop_update_retry.py

| Group | Classification | Evidence |
| --- | --- | --- |
| explicit retry keeps previous records and needs a new acknowledgement (×n phases) | gap closed (G-REC-9) | Closed by helper_vectors "portable: an explicit retry after a recovery start ..." for launch_failed, launching and launched (a new generation, its own acknowledgement, the earlier records kept, the old nonce refused) |
| a failed retry keeps the new pending generation | gap closed (G-REC-10) | Closed by helper_vectors "portable: a failed retry keeps its new generation" (restart_failed, the old nonce stale_restart, the new generation retried) |
| the real owner refuses a retry (OwnerConflict) | gap open (G-ADM-1) |  |
| a stale authorized recovery is rejected under the owner lock before migration | gap open (G-ADM-2) |  |
| partial generation creation never replaces the selected intent | gap closed (G-FLT-25) | Closed by preparation_vectors "fault: a recovery start interrupted before its selection keeps the selected one" (fault plan (sylvia-owner's test-only `fault-plan` feature; check.sh runs it in target/faults)) |
| the reviewed restart nonce is required by the recovery handoff | covered | helper "main: recovery" (nonce None and a wrong nonce) |
| retention limit visible before handoff | gap closed (G-REC-6) | Closed by preparation_vectors "the recovery start limit is visible before a handoff" (restart_capacity false and the repair-review message; the handoff refused and the selected start kept). Packaged recovery is still unqualified, so the handoff is refused for that reason first |

### test_webui.py

| Group | Classification | Evidence |
| --- | --- | --- |
| command adapter keeps nested game choices, rejects host paths | covered | webui/mod.rs renames_arguments_like_python; webui-guard "argument renaming", host-only commands |
| browser real owner: action, replay, export, reopen, origin boundary | covered | webui-guard, webui-exports |
| stream reconnect, Stop and a saved manual retry through the host | gap open (G-WEB-7) | the WebUI sessions have no stream |

### test_alpha_f6_local_transport.py

| Group | Classification | Evidence |
| --- | --- | --- |
| wrong owner command rejected; snapshot projection read-only | covered | tests/protocol.rs (unknown method), every session's reads |
| emitted tokens fan out to the live listener | covered | stop-redirect (late reply read while running), stream-leases |
| a dead listener arms the disconnect grace | covered | stream-leases (disconnected: stale, then the grace deadline) |
| slow local prefill gets the initial attachment window | gap closed (G-LEASE-1) | Closed by session lease-grace (real timers: the initial attachment window outlives the 15 s lease; a quiet renderer is disconnected, then cancelled after the 30 s grace; a disconnected one is cancelled and a reconnect after it refused; a Builder provider stream cancelled after its grace) |
| missing heartbeat arms grace and cancels | gap closed (G-LEASE-1) | Closed by session lease-grace (real timers: the initial attachment window outlives the 15 s lease; a quiet renderer is disconnected, then cancelled after the 30 s grace; a disconnected one is cancelled and a reconnect after it refused; a Builder provider stream cancelled after its grace) |
| fast reattach replays while active | covered | stream-leases (reconnected: replay, generation 2) |
| a stale grace timer cannot cancel after a reconnect | gap closed (G-LEASE-2) | Closed by session lease-grace (a disconnect and a quick reconnect; the first grace timer runs out without cancelling the attempt) |
| reconnect replays canonical and provisional | covered | stream-leases reconnect replay; stop-redirect |
| Stop cancels and keeps committed mechanics | covered | stop-redirect, reopen |
| grace expiry cancels narration | gap closed (G-LEASE-1) | Closed by session lease-grace (real timers: the initial attachment window outlives the 15 s lease; a quiet renderer is disconnected, then cancelled after the 30 s grace; a disconnected one is cancelled and a reconnect after it refused; a Builder provider stream cancelled after its grace) |
| reconnect after the grace elapsed rejected | gap closed (G-LEASE-1) | Closed by session lease-grace (real timers: the initial attachment window outlives the 15 s lease; a quiet renderer is disconnected, then cancelled after the 30 s grace; a disconnected one is cancelled and a reconnect after it refused; a Builder provider stream cancelled after its grace) |
| a stale disconnect cannot cancel a reconnected attachment | covered | stream-leases (disconnect stale after reconnect) |
| retryable interruption projected after Stop | covered | stop-redirect (Retry offer), reopen |
| supervisor shutdown cancels pending narration | covered | reopen (shutdown with a held reply, then restart) |

### test_alpha_f6d_owner_process.py

| Group | Classification | Evidence |
| --- | --- | --- |
| wire messages ASCII-safe | covered | protocol.rs writes_ascii_compact_lines |
| rejected requests leave the owner available | covered | tests/protocol.rs launch_validation_and_shutdown; local-services request checks |
| ChatGPT connection keeps its safe rejection message | covered | account-connections (ChatGPT refused actions) |
| UTF-8 desktop commands read under the Windows encoding | covered | sessions send non-ASCII names (builder-chat-create, ready-campaigns "The Cartographer's Wake"); check a non-ASCII chat name |
| content-free runtime diagnostics | covered | local-services diagnostics; diagnostics.rs |
| handshake, command, restart smoke | covered | startup, reopen |
| installs a selected package file without returning a private path | covered | package-install |
| browses and exports an installed package without campaign data | covered | package-reads |
| executes an admitted package across restart | covered | reopen, action-commands |
| recovers an archive imported from another storage root | covered | webui-exports (recovery of the downloaded archive); check other-root |

### test_provider_session_transport_projection.py

| Group | Classification | Evidence |
| --- | --- | --- |
| each admitted transport has a safe saved-session projection (×transports ×roles) | gap open (G-RSN-1) | chat_completions: session-switches; the other transports are not recorded |
| an unregistered transport fails closed | covered | chat_start_vectors, resolve_chat_start_vectors, resolver_vectors ("Configured model transport is unsupported") |
| native Gemini invents no reasoning capability | gap open (G-RSN-1) |  |
| native Gemini Builder history survives reopen | gap open (G-RSN-1) |  |

### test_owner_reasoning_selection.py

| Group | Classification | Evidence |
| --- | --- | --- |
| defaults, saved and next-reply selections are distinct | covered | session-switches; session_reasoning_vectors |
| invalid selection and model switch keep the saved chat | covered | session-switches refusals |
| stale saved and once preferences cleared independently (×2) | covered | session-switches ("cleared") |
| one-reply model validates its effective effort, keeps defaults | gap, Friday check (G-RSN-3) | the stand-in offers no efforts, so a one-reply model's effort is never validated; left to the Friday installed-app check (see that section) |
| mode default and unknown capabilities honest | covered | session_reasoning_vectors |
| effort change rejected during active generation | gap, Friday check (G-RSN-2) | no live generation in session-switches; left to the Friday installed-app check (see that section) |
| Builder turn keeps effort through tools, consumes the override (×2) | gap, Friday check (G-RSN-2) | the stand-in offers no efforts; left to the Friday installed-app check (see that section) |
| GM failed once consumed; manual retry uses current selection | gap, Friday check (G-RSN-2) | the retry: fail-retry; the effort it uses is not recorded; left to the Friday installed-app check (see that section) |
| preparing request rejects setting changes, cleans up once (×n) | gap, Friday check (G-RSN-2) | left to the Friday installed-app check (see that section) |

### test_alpha_f6c_canonical_frontend.py

| Group | Classification | Evidence |
| --- | --- | --- |
| create_campaign / execute_action / player_projection blocked without a verified handshake | covered | tests/protocol.rs a_bad_launch_ends_the_owner_without_a_reply, launch_validation_and_shutdown (no command answers before the verified launch); check the three methods |

### test_alpha_f6_desktop_ownership.py

| Group | Classification | Evidence |
| --- | --- | --- |
| decide becomes owner when the lock is free / attaches a client when the owner is alive / recovers when the lock is held but the port is dead (×3) | n/a | Python's supervisor probe; the Rust desktop runs tauri-plugin-single-instance (src-tauri/src/lib.rs) |
| install_package and snapshot route through the supervisor (×2) | covered | package-install, campaign-snapshots |
| unverified or wrong handshake blocks commands (×2) | covered | tests/protocol.rs |
| supervisor context manager acquires and shuts down | covered | tests/protocol.rs closing_input_ends_the_owner_cleanly; startup |
| a second instance that decides client never opens the database | n/a | Python's supervisor probe; the Rust desktop runs tauri-plugin-single-instance (src-tauri/src/lib.rs), so a second launch never starts an owner or opens the database |

### test_alpha_f6e_owner_session_transport.py

| Group | Classification | Evidence |
| --- | --- | --- |
| 1 slow display read keeps navigation available | gap open (G-DSP-1) | display-load cancellation: local-services; a slow read beside navigation is not recorded |
| 2 display cancel skips queued and late reads, finishes admitted | covered | local-services (display-load cancellation) |
| 3 testing startup enables current-process full audit (SYLVIA_GM_TEST_FULL_AUDIT) | gap closed (G-AUD-1) | Closed by session full-audit-launch; **Rust fixed** (SYLVIA_GM_TEST_FULL_AUDIT=1 was ignored) |
| 4 model switch current, once, global, restart exact | covered | submit-refusals (/model: by name, by id, next reply only, Settings too) |
| 5 once model consumed when the provider fails | gap, Friday check (G-RSN-3) | left to the Friday installed-app check (see that section) |
| 6 model switch rejected during active Builder generation | gap, Friday check (G-RSN-2) | left to the Friday installed-app check (see that section) |
| 7 direct DM creation without a Builder artifact rejected | covered | turn-refusals / campaign-construction |
| 8 lists safe models, persists selected identity | covered | provider-settings, account-connections |
| 9 loads exact models from its data folder config | covered | provider-settings (resolver reloads) |
| 10 provider settings save, reload, remove without echoing keys | covered | provider-settings |
| 11 LM Studio discovery uses the explicit local endpoint | covered | sylvia-provider discovery_vectors.json and config_vectors.json (the LM Studio preset's local endpoint) |
| 12 submission persists provider talk through the canonical session | covered | ruleless-turn, stop-redirect |
| 13 Builder provider stream interrupt and reconnect do not stop the session | covered | stream-leases (provider stream) |
| 14 Builder provider disconnect grace cancels unfinished work | gap closed (G-LEASE-1) | Closed by session lease-grace (real timers: the initial attachment window outlives the 15 s lease; a quiet renderer is disconnected, then cancelled after the 30 s grace; a disconnected one is cancelled and a reconnect after it refused; a Builder provider stream cancelled after its grace) |
| 15 Builder provider reattach before its first heartbeat | covered | stream-leases |
| 16 exact generation after attachment claim | covered | stream-leases (generation required, stale) |
| 17 initial attachment window before first heartbeat | gap closed (G-LEASE-1) | Closed by session lease-grace (real timers: the initial attachment window outlives the 15 s lease; a quiet renderer is disconnected, then cancelled after the 30 s grace; a disconnected one is cancelled and a reconnect after it refused; a Builder provider stream cancelled after its grace) |
| 18 campaign start keeps transport available for stream heartbeat | gap closed (G-LEASE-3) | Closed by session start-heartbeat (an opening held by the stand-in's new [hold-opening] marker; heartbeats, status and the index answer while start_dm_session waits; Stop then interrupts it) |
| 19 stop_agent_session cancels a live Builder provider and fences output | gap closed (G-STOP-1) | Closed by sessions builder-stops (stop_agent_session and owner shutdown against a held Builder reply: cancelled, nothing kept, the chat still usable after relaunch), gm-stops (stop_agent_session against a held GM reply) and retry-stop (Stop overtakes a blocked manual Retry, its prose discarded, the Retry offer still redirects); the stand-in's new [fail-hold] marker |
| 20 Stop after Builder segment completion keeps completed talk | gap open (G-STOP-3) | needs the Builder held after one completed segment and before the next, which the stand-in cannot do (it holds a whole reply); planned with the G-FLT fault plan |
| 21 owner shutdown cancels a live Builder provider, fences output | gap closed (G-STOP-1) | Closed by sessions builder-stops (stop_agent_session and owner shutdown against a held Builder reply: cancelled, nothing kept, the chat still usable after relaunch), gm-stops (stop_agent_session against a held GM reply) and retry-stop (Stop overtakes a blocked manual Retry, its prose discarded, the Retry offer still redirects); the stand-in's new [fail-hold] marker |
| 22 owner shutdown cancels a blocked provider before closing | gap closed (G-STOP-2) | Closed by session builder-stops (shutdown while the Builder's provider is held: the reply is cancelled and the owner closes) |
| 23 shutdown overtakes a DM attempt before lease publication | gap open (G-GATE-2) | timing |
| 24 stop_agent_session cancels a live provider before marking stopped | gap closed (G-STOP-1) | Closed by sessions builder-stops (stop_agent_session and owner shutdown against a held Builder reply: cancelled, nothing kept, the chat still usable after relaunch), gm-stops (stop_agent_session against a held GM reply) and retry-stop (Stop overtakes a blocked manual Retry, its prose discarded, the Retry offer still redirects); the stand-in's new [fail-hold] marker |
| 25 Stop overtakes a pending owner submission and cancels the provider | gap closed (G-STOP-1) | Closed by sessions builder-stops (stop_agent_session and owner shutdown against a held Builder reply: cancelled, nothing kept, the chat still usable after relaunch), gm-stops (stop_agent_session against a held GM reply) and retry-stop (Stop overtakes a blocked manual Retry, its prose discarded, the Retry offer still redirects); the stand-in's new [fail-hold] marker |
| 26 Stop overtakes a blocked manual retry, discards retry prose | gap closed (G-STOP-1) | Closed by sessions builder-stops (stop_agent_session and owner shutdown against a held Builder reply: cancelled, nothing kept, the chat still usable after relaunch), gm-stops (stop_agent_session against a held GM reply) and retry-stop (Stop overtakes a blocked manual Retry, its prose discarded, the Retry offer still redirects); the stand-in's new [fail-hold] marker |

### test_desktop_update_owner_lifecycle.py

| Group | Classification | Evidence |
| --- | --- | --- |
| reserve, abort and stale shutdown leave the owner and data usable | covered | desktop-update session (reserve, duplicate, stale abort and shutdown, shutdown ok); update-gates (abort, then a turn) |
| a worker admitted before lease publication cannot be overtaken | gap open (G-GATE-2) | timing |
| an admitted projection must finish before a restart reservation | gap open (G-GATE-2) | timing |
| a reserved shutdown exits normally without model or mechanics replay | covered | desktop-update session (reserve, then desktop_update_shutdown ok) |

### test_frontend_saved_sessions.py

| Group | Classification | Evidence |
| --- | --- | --- |
| runs tests/frontend_saved_sessions.test.cjs | covered | that file runs on its own (98 tests pass on main) |

### test_stop_resume_owner_contract.py

| Group | Classification | Evidence |
| --- | --- | --- |
| the Stop and resume contract fixtures against the real owner | gap closed (G-CJS-1) | Closed by browser sessions stop-resume-contract, webui-private-proxy, webui-logout-loss, webui-expiry-recovery (Rust host; the expiry route is the never-shipped browser-hooks feature) |

### test_network_graph_frontend.py

| Group | Classification | Evidence |
| --- | --- | --- |
| the graph renderer names no intrusion mechanics; accessible labels | gap closed (G-FE-1) | Closed by tests/frontend_source_guards.test.cjs |
| graph actions send only declared current-revision selections | covered | tests/frontend_network_actor_selection.test.cjs, which this Python test ran |
| cross-surface navigation uses projected identities and escapes them | gap closed (G-FE-1) | Closed by tests/frontend_source_guards.test.cjs |

### test_tactical_grid_frontend.py

| Group | Classification | Evidence |
| --- | --- | --- |
| the grid is host-owned, accessible and names no ruleset assumptions | gap closed (G-FE-1) | Closed by tests/frontend_source_guards.test.cjs |
| previews use the owner's projection, never client estimates | gap closed (G-FE-1) | Closed by tests/frontend_source_guards.test.cjs |
| a panel intent rechecks authority and sends only its declared selection | gap closed (G-FE-1) | Closed by tests/frontend_source_guards.test.cjs |
| the Tauri bridge carries the selection with no authority bypass | gap closed (G-FE-1) | Closed by tests/frontend_source_guards.test.cjs |

### test_linux_desktop_build.py

| Group | Classification | Evidence |
| --- | --- | --- |
| PyInstaller exclusions, sidecar command, Windows codec inputs (×3) | n/a | the Python sidecar build; flagged under release payload |
| Linux bundle settings only add to the shared Tauri configuration | n/a | release configuration; flagged under release payload |
| the browser host names the system its owner runs on | covered | webui-guard application_info (platform: windows; linux in the Linux recording) |
| Linux file dialogs need no desktop helpers and never open in the bundle folder | gap open (G-LNX-1) | a source check of src-tauri still held only by Python |
| Linux error boxes cannot wait for the loop that draws them | gap open (G-LNX-1) | as above |
| a missing Codex runtime says what to do on each platform | covered | sylvia-provider runtime_vectors.json and runtime_process.rs (missing_runtime_message) |
| the desktop shell names the owner and private data folder per platform (0o700) | gap open (G-LNX-1) | as above |

### test_chatgpt_kept_thread_rules.py

| Group | Classification | Evidence |
| --- | --- | --- |
| nothing is left kept once nothing could continue it (owner releases on a model switch and a reload without the model) (×5) | gap, Friday check (G-KEEP-1) | provider side: lane 4's pools generation/close-all/release-by-model; left to the Friday installed-app check (see that section) |
| a reload that still offers the model keeps its thread | gap, Friday check (G-KEEP-1) | left to the Friday installed-app check (see that section) |
| a completed sign-in closes threads kept during the consent | gap, Friday check (G-KEEP-1) | provider side: lane 4's chatgpt_vectors accounts; left to the Friday installed-app check (see that section) |

### test_claude_persistent_process.py

| Group | Classification | Evidence |
| --- | --- | --- |
| nothing is left kept once nothing could continue it (owner releases) (×5) | gap, Friday check (G-KEEP-2) | provider side: lane 4's kept_vectors pools release-model/release-all/other-home-closes; left to the Friday installed-app check (see that section) |
| a reload that still offers the model keeps its process | gap, Friday check (G-KEEP-2) | provider side: settings logout/login; left to the Friday installed-app check (see that section) |

### test_pes82_chatgpt_failures.py

| Group | Classification | Evidence |
| --- | --- | --- |
| Builder capacity notice survives the owner transport, manual continuation works | gap, Friday check (G-KEEP-3) | provider side: lane 4's failed-serverOverloaded (ModelCapacityError); fail-retry covers a generic GM mid-stream failure only; left to the Friday installed-app check (see that section) |

## Tooling (not applicable)

These check Python tooling, CI or code Rust does not ship; they stay with their scripts.

| File | Why |
| --- | --- |
| test_ci_diagnostics.py | scripts/stage_journey_diagnostics.py: CI evidence staging |
| test_ci_selection.py | scripts/select_checks.py and friends: which checks a diff selects |
| test_docs_index.py | scripts/check-docs-index.sh |
| test_feature_map.py | scripts/check_supported_journeys.py's feature map |
| test_journey_fixture_inputs.py | the Python journey runner's fixture inputs |
| test_journey_pool.py | the Python journey runner's worker pool |
| test_journey_progress.py | the Python journey runner's progress and receipts |
| test_known_test_defects.py | scripts/known_test_defects.py |
| test_machine_shares.py | scripts/merge_machine_shares.py: split runs |
| test_supported_journey_gate.py | scripts/check_catalog.py and platform_exclusions: the pytest gate |
| test_test_inventory.py | scripts/test_inventory.py (registers every test file) |
| test_python_quality.py | ruff and mypy over the Python source |
| test_architecture_guards.py | Python import direction and type-check ratchets; its browser-test rewrite ratchet guards the frontend and still runs |
| test_linux_dev_setup.py | scripts/setup_linux_dev.sh |
| test_linux_installed_check.py | scripts/qa: the installed-Linux checklist, its stand-in and guards |
| test_sylviabench_checks.py | SylviaBench (a separate private benchmark) |
| test_sylviabench_comparison.py | SylviaBench |
| test_sylviabench_gameplay.py | SylviaBench (its real-owner cases drive the Python owner) |
| test_sylviabench_timeout.py | SylviaBench |
| test_qa_attached_request.py | tests/qa_attached_request.py: a QA harness |
| test_desktop_update_signer.py | scripts/sign_desktop_update.py: maintainer signing, not shipped |
| test_build_workspace.py | sylvia_gm.build_workspace: build scratch clean-up (ledger: pending, not shipped) |
| test_pyav_release_packaging.py | PyAV codec staging for the Python owner; Rust dictation has no PyAV |
| test_updater_move_observer.py | a Python test helper (tests/desktop_update_move_checks.py); the Rust vector tests check their own moves |
| test_command_registry.py (one case) | the frozen owner's PyInstaller hidden imports; Rust dispatch is static |

## Release payload (not applicable to the owner; flagged)

These check what a release ships. They test the Python release build; **the Rust release build needs an equivalent before it ships**. Not closed here.

| File | Tests | What a player gets |
| --- | --- | --- |
| test_alpha_09_release_artifact.py | 31 | the release layout (canonical, hash-exact, self-verifying), version forms, the Windows builder selecting exact bundles, NSIS and MSI qualification (isolated, manifest-bound, removes the install, refuses existing state, cleans partial installs), the installed owner backup, notice inputs and the Rust notice companions |
| test_covered_source_delivery.py | 6 | the covered-source archive offered with a release |
| test_fc01_release_exclusions.py | 26 | what the owner sidecar may package: selected Plans, character files, the data inventory, no private siblings |
| test_linux_bundled_notices.py | 7 | Linux bundled-library notices |
| test_linux_release_artifact.py | 25 | the Linux AppImage layout, its notices and builder |
| test_nsis_owned_cleanup.py | 12 | installer qualification clean-up |
| test_portable_release_recipe.py | 5 | the portable artifact is deterministic, an overlay keeps local data, and its marker and payload manifest verify |
| test_release_identity_gate.py | 5 | no private names in the source or in release archives |
| test_tutorial_assets.py | 1 | tutorial artwork and its packaged crops keep their recorded bytes |
| test_webui_packaging.py (two cases) | 2 | the packaged WebUI uses the bundled frontend, and its asset inventory is explicit |
| test_local_dictation.py (one case) | 1 | the packaged speech runtime and its notices |
| test_linux_desktop_build.py (three cases) | 3 | PyInstaller exclusions, the sidecar command and codec inputs |

## Left to the Friday installed-app check (flagged)

These need a real account behind the installed app, so they cannot be made deterministic here. The project manager runs them from this list on the installed app. Why each gap needs it:

- **G-RSN-2:** Reasoning efforts are offered only for real HTTPS provider endpoints (configure_reasoning) or by the ChatGPT runtime's own model/list. The loopback stand-in gets none, and there is no owner-level Codex stand-in (lane 4's harness is provider-level).
- **G-RSN-3:** The same: a one-reply model's effort can only be chosen on a model that offers efforts.
- **G-KEEP-1:** Owner side of ChatGPT kept threads (handed over by lane 4; lane 4 covers the provider side): the owner's releases need a real ChatGPT runtime behind the owner.
- **G-KEEP-2:** Owner side of Claude Code's kept process (handed over by lane 4): the releases need a real Claude Code runtime behind the owner.
- **G-KEEP-3:** Handed over by lane 4: ModelCapacityError is raised only by the ChatGPT provider, when the service reports serverOverloaded.

Turn on Settings → Admin → Enable Full Audit first, then use Search audit entries (or Open live inspector) to read the records named below.

| # | Gap | Group | Provider | Steps | Expected |
| --- | --- | --- | --- | --- | --- |
| 1 | G-RSN-2 | effort change rejected during active generation | ChatGPT sign-in, a model that lists reasoning levels | In a GM chat, send a message. While the reply is still streaming, open the Reasoning button beside the model picker and change Effort · this chat. | The change is refused: the hint reads "Reasoning could not be changed. Wait for the reply to finish, then choose an available level or Mode default." The reply finishes normally. After it ends, the same change works. |
| 2 | G-RSN-2 | Builder turn keeps effort through tools, consumes the override (×2) | ChatGPT sign-in, a model that lists at least two reasoning levels | In a Builder chat, set Effort · this chat to the lowest level and Effort · next reply only to the highest. Send a request that makes the Builder use tools, such as "Draft a short NPC and save it to the campaign files". Then send a second, ordinary request. | Every model request of the first reply, including its tool rounds, carries the highest level (Full Audit). After it, Effort · next reply only is cleared and the button shows the this-chat level. The second reply carries the lowest level. |
| 3 | G-RSN-2 | GM failed once consumed; manual retry uses current selection | ChatGPT sign-in | In a GM chat, set Effort · next reply only to a level other than this chat's. Send a message and make it fail part-way (turn the network off while it streams, then on again). Press Retry. | After the failure, Effort · next reply only is cleared (the hint says next-reply choices clear after an attempted reply, including a failed one). The Retry carries this chat's level, not the cleared next-reply level (Full Audit). |
| 4 | G-RSN-2 | preparing request rejects setting changes, cleans up once (×n) | ChatGPT sign-in | Send a GM message and, before any text appears, change Effort · this chat, then try to switch the model. | Both changes are refused with the "could not be changed" hints. After the reply, the Reasoning and model pickers show one consistent saved value and a fresh change works once. |
| 5 | G-RSN-2 | 6 model switch rejected during active Builder generation | ChatGPT sign-in, two configured models | In a Builder chat, send a request. While it streams, open the model picker, choose the other model and Use here. | Refused: "The model could not be changed. Wait for the reply to finish…". The chat keeps its model. After the reply, the switch works. |
| 6 | G-RSN-3 | one-reply model validates its effective effort, keeps defaults | ChatGPT sign-in, two models whose reasoning levels differ | In a GM chat on model A, set Effort · this chat to a level model B does not offer. Choose model B with Next reply only, then send a message. | Before sending, the Reasoning button asks to choose a supported level for B (the saved level is marked unavailable). After choosing one and sending, the reply runs on B at that level. Afterwards the chat is back on model A with its saved this-chat level unchanged. |
| 7 | G-RSN-3 | 5 once model consumed when the provider fails | ChatGPT sign-in, two configured models | Choose model B with Next reply only, send a GM message and make it fail part-way (network off while it streams). Press Retry. | After the failure the chat shows its own model again (the next-reply model is consumed). The Retry runs on the chat's own model (Full Audit). |
| 8 | G-KEEP-1 | nothing is left kept once nothing could continue it (owner releases on a model switch and a reload without the model) (×5) | ChatGPT sign-in, two configured models; Full Audit on | Get two GM replies on model A. Switch the chat to model B (Use here) and get a reply. Then in Settings → Models remove model A, reopen Settings, and switch the chat back to A if it is still offered elsewhere. | The second reply on A shows sylvia/thread_reuse with kept true. After the switch to B, a sylvia/thread_reuse_closed record appears and no later reply reuses A's thread (kept false). |
| 9 | G-KEEP-1 | a reload that still offers the model keeps its thread | ChatGPT sign-in; Full Audit on | Get a GM reply, open and close Settings → Models (the provider list reloads with the model still offered), then get another reply. | The second reply's sylvia/thread_reuse shows kept true: the thread survived the reload. |
| 10 | G-KEEP-1 | a completed sign-in closes threads kept during the consent | ChatGPT sign-in; Full Audit on | Get a GM reply. In Settings → Accounts start the ChatGPT sign-in again and complete it in the browser. Then get another reply. | A sylvia/thread_reuse_closed record appears when the sign-in completes, and the next reply shows kept false. |
| 11 | G-KEEP-2 | nothing is left kept once nothing could continue it (owner releases) (×5) | Claude Code login; Full Audit on; Task Manager (or ps) open | Get a GM reply on a Claude Code model: a claude process stays running. Switch the chat to a non-Claude model (Use here). In another try, sign out of Claude Code in Settings → Accounts instead. | In both cases the claude process exits shortly after. The next Claude Code reply's claude/process_reuse shows kept false. |
| 12 | G-KEEP-2 | a reload that still offers the model keeps its process | Claude Code login; Full Audit on; Task Manager (or ps) open | Get a GM reply on a Claude Code model, open and close Settings → Models, then get another reply. | The same claude process (same PID) serves both replies; claude/process_reuse shows kept true. |
| 13 | G-KEEP-3 | Builder capacity notice survives the owner transport, manual continuation works | ChatGPT sign-in. Opportunistic: it needs the service to report overload, which cannot be forced | If a Builder reply ever fails with the capacity message during the Friday run, note it, then press Continue or Retry once the model is available again. | The Builder shows "The selected model is at capacity. Saved work is kept. Try again later or choose another model for this chat." Nothing is lost, and the continuation succeeds. If no overload happens, record "not met". |

## Browser tests (tests/*.cjs)

| File | Tests | Classification | Evidence |
| --- | --- | --- | --- |
| frontend_act_markers.test.cjs | 3 | covered by itself | frontend only; passes on main |
| frontend_action_sequence_bridge.test.cjs | 8 | covered by itself | frontend only; passes on main |
| frontend_activity_lifecycle.test.cjs | 12 | covered by itself | frontend only; passes on main |
| frontend_agent_activity.test.cjs | 11 | covered by itself | frontend only; passes on main |
| frontend_audit_paging.test.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_backend_map_preview.test.cjs | 10 | covered by itself | frontend only; passes on main |
| frontend_builder_questions.browser.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_campaign_endings.test.cjs | 3 | covered by itself | frontend only; passes on main |
| frontend_campaign_party.test.cjs | 53 | covered by itself | frontend only; passes on main |
| frontend_campaign_plan_browser.browser.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_campaign_rules_update.browser.cjs | 1 | reassigned to lane 1 | G-CJS-2 (drives Python's in-process fixture server): reassigned to lane 1, see `lane-1.md` |
| frontend_campaign_sequel.browser.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_campaign_start.test.cjs | 2 | covered by itself | frontend only; passes on main |
| frontend_character_card_import.browser.cjs | 2 | covered by itself | frontend only; passes on main |
| frontend_character_chat.browser.cjs | 4 | covered by itself | frontend only; passes on main |
| frontend_character_equipment.test.cjs | 5 | covered by itself | frontend only; passes on main |
| frontend_character_inspection.browser.cjs | 0 | covered by itself | frontend only; passes on main |
| frontend_character_selection.test.cjs | 2 | covered by itself | frontend only; passes on main |
| frontend_character_target.test.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_chat_start.browser.cjs | 4 | covered by itself | frontend only; passes on main |
| frontend_chat_start.test.cjs | 27 | covered by itself | frontend only; passes on main |
| frontend_claude_connection.browser.cjs | 5 | covered by itself | frontend only; passes on main |
| frontend_compact_queue.test.cjs | 10 | covered by itself | frontend only; passes on main |
| frontend_content_security.browser.cjs | 2 | covered by itself | frontend only; passes on main |
| frontend_coordinate_zone_legend.cjs | 0 | covered by itself | frontend only; passes on main |
| frontend_default_queue.test.cjs | 17 | covered by itself | frontend only; passes on main |
| frontend_desktop_drafts.test.cjs | 7 | covered by itself | frontend only; passes on main |
| frontend_desktop_startup.test.cjs | 16 | covered by itself | frontend only; passes on main |
| frontend_desktop_updates.browser.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_desktop_updates.test.cjs | 11 | covered by itself | frontend only; passes on main |
| frontend_dictation.browser.cjs | 3 | covered by itself | frontend only; passes on main |
| frontend_dictation.test.cjs | 14 | covered by itself | frontend only; passes on main |
| frontend_floating_panels.browser.cjs | 5 | covered by itself | frontend only; passes on main |
| frontend_floating_panels.test.cjs | 2 | covered by itself | frontend only; passes on main |
| frontend_game_controls.test.cjs | 9 | covered by itself | frontend only; passes on main |
| frontend_home.browser.cjs | 7 | covered by itself | frontend only; passes on main |
| frontend_integration_seams.browser.cjs | 2 | covered by itself | frontend only; passes on main |
| frontend_local_diagnostics.test.cjs | 4 | covered by itself | frontend only; passes on main |
| frontend_map_camera.browser.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_map_header.browser.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_map_initial_camera.browser.cjs | 2 | covered by itself | frontend only; passes on main |
| frontend_map_initial_camera.test.cjs | 4 | covered by itself | frontend only; passes on main |
| frontend_map_presentation.test.cjs | 19 | covered by itself | frontend only; passes on main |
| frontend_mechanics_choices.test.cjs | 10 | covered by itself | frontend only; passes on main |
| frontend_model_settings.browser.cjs | 12 | covered by itself | frontend only; passes on main |
| frontend_network_actor_selection.test.cjs | 7 | covered by itself | frontend only; passes on main |
| frontend_panel_drag.browser.cjs | 4 | covered by itself | frontend only; passes on main |
| frontend_panel_host.test.cjs | 12 | covered by itself | frontend only; passes on main |
| frontend_panel_looks.browser.cjs | 9 | covered by itself | frontend only; passes on main |
| frontend_panel_looks.test.cjs | 6 | covered by itself | frontend only; passes on main |
| frontend_panel_startup.browser.cjs | 2 | covered by itself | frontend only; passes on main |
| frontend_panel_workspace.test.cjs | 18 | covered by itself | frontend only; passes on main |
| frontend_party_panel_actions.test.cjs | 42 | covered by itself | frontend only; passes on main |
| frontend_piece_table.test.cjs | 3 | covered by itself | frontend only; passes on main |
| frontend_player_actions.test.cjs | 7 | covered by itself | frontend only; passes on main |
| frontend_ready_campaigns.test.cjs | 14 | covered by itself | frontend only; passes on main |
| frontend_result_card_actions.test.cjs | 9 | covered by itself | frontend only; passes on main |
| frontend_result_coverage.test.cjs | 4 | covered by itself | frontend only; passes on main |
| frontend_result_migration.browser.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_result_migration.test.cjs | 10 | covered by itself | frontend only; passes on main |
| frontend_rig_motion.browser.cjs | 9 | covered by itself | frontend only; passes on main |
| frontend_saved_choice_commit.test.cjs | 1 | reassigned to lane 1 | G-CJS-3 (projections from Python's authority fixture): reassigned to lane 1, see `lane-1.md` |
| frontend_saved_equipment.browser.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_saved_sessions.test.cjs | 98 | covered by itself | frontend only; passes on main |
| frontend_settings_layout.browser.cjs | 15 | covered: runs against the Rust host | 24 of 26 pass by themselves; the two receipt subtests run on the Rust host's envelope in browser session webui-owner-eof (SYLVIA_TEST_HOST_RECEIPT); G-CJS-4 closed |
| frontend_shared_queue.test.cjs | 21 | covered by itself | frontend only; passes on main |
| frontend_shell.browser.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_shell_layout.browser.cjs | 15 | covered by itself | frontend only; passes on main |
| frontend_shot_playback.test.cjs | 17 | covered by itself | frontend only; passes on main |
| frontend_spell_roll_occurrences.cjs | 0 | covered by itself | frontend only; passes on main |
| frontend_starter_characters.browser.cjs | 0 | covered by itself | frontend only; passes on main |
| frontend_stop_resume_contract.test.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_stop_resume_journeys.browser.cjs | 8 | covered by itself | frontend only; passes on main |
| frontend_suite_order_categories.browser.cjs | 3 | covered by itself | frontend only; passes on main |
| frontend_suite_roster_strip.browser.cjs | 2 | covered by itself | frontend only; passes on main |
| frontend_support_report.browser.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_support_report.test.cjs | 6 | covered by itself | frontend only; passes on main |
| frontend_tile_actions.browser.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_tile_table.browser.cjs | 2 | covered by itself | frontend only; passes on main |
| frontend_tutorials.browser.cjs | 2 | covered by itself | frontend only; passes on main |
| frontend_update_recovery.browser.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_update_recovery.test.cjs | 9 | covered by itself | frontend only; passes on main |
| frontend_upload_outcomes.test.cjs | 2 | covered by itself | frontend only; passes on main |
| frontend_weapon_card.test.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_weapon_reload.browser.cjs | 1 | covered by itself | frontend only; passes on main |
| frontend_weapon_reload.test.cjs | 7 | covered by itself | frontend only; passes on main |
| frontend_weapon_reload_queue.test.cjs | 7 | covered by itself | frontend only; passes on main |
| frontend_webui_bridge.test.cjs | 7 | covered by itself | frontend only; passes on main |
| frontend_webui_mobile.test.cjs | 7 | covered by itself | frontend only; passes on main |
| frontend_webui_navigation.browser.cjs | 2 | covered by itself | frontend only; passes on main |
| stop_resume_owner_contract.cjs | 1 | covered: runs against the Rust host | browser session stop-resume-contract |
| webui_expiry_recovery.cjs | 1 | covered: runs against the Rust host | browser session webui-expiry-recovery (hooked host) |
| webui_logout_loss.cjs | 1 | covered: runs against the Rust host | browser session webui-logout-loss |
| webui_private_proxy.cjs | 1 | covered: runs against the Rust host | browser session webui-private-proxy |
| weekend_candidate_lite.cjs | 1 | covered: runs against the Rust host | browser sessions weekend-candidate-local and -private (an SRD Lite ready campaign; the campaign id is now an environment variable) |

## Open gaps

Each open gap, with every group it covers. Families first: what closing them needs.

### G-FLT: fault injection in the desktop update's file operations

Closed in part 3 through the test-only fault plan, except G-FLT-16 (disk full during a download: it goes through the real HTTPS transport writing its stage, which no vector harness drives; deterministic with a transport-level vector, not yet written) and G-FLT-26 (a process starting right after the verified copy).

- **G-FLT-16**: test_desktop_update_transport.py: disk full during download
- **G-FLT-26**: test_desktop_update_installed_retirement.py: a process starting right after the verified copy (application_busy)

### G-CHK: checkpoint edge cases

G-CHK-4 is closed. G-CHK-1 (a committed WAL left by an unclean exit) is deterministic with a crashed-writer fixture, not yet written. G-CHK-3 (a reparse-point database): Python's test fakes the file attribute; a real one needs a file symbolic link, which Windows allows only with developer mode or admin, so it is not deterministic on the Windows check machine.

- **G-CHK-3**: test_desktop_update_checkpoint.py: reparse-point database rejected before open (unsafe_checkpoint)

### G-ADM: the authority owner's own lock during update steps

Needs a vector that holds the real owner lock while recovery runs.

- **G-ADM-1**: test_desktop_update_checkpoint.py: live owner lock refuses restore even if the caller claims exit; test_desktop_update_atomic_admission.py: the real authority owner's lock excludes apply, restore and rollback (OwnerConflict); test_desktop_update_recovery.py: one data lock spans restore and application rollback; test_desktop_update_retry.py: the real owner refuses a retry (OwnerConflict)
- **G-ADM-2**: test_desktop_update_atomic_admission.py: before-migration validation holds the owner lock and releases it on rejection (stale_restart); test_desktop_update_atomic_admission.py: the owner revalidates the selection before migration (update_recovery_required), data unchanged (×2); test_desktop_update_retry.py: a stale authorized recovery is rejected under the owner lock before migration

### G-CTL: held timing in the controller and service

A held checkpoint, initialisation races and late projections; the transport's new hold step can drive some of them.

- **G-CTL-11**: test_desktop_update_service.py: late boot recovery projection cannot overwrite completed startup
- **G-CTL-8**: test_desktop_update_prepare_service.py: busy while an admitted checkpoint runs; abort and shutdown wait for it
- **G-CTL-9**: test_desktop_update_service.py: recovery initialisation off the owner lane, no automatic check; test_desktop_update_service.py: close during initialisation → updater_closed

### G-WEB: the WebUI host

Owner faults behind the host are closed by the scripted owner (G-WEB-2, G-WEB-5); its remaining cases are G-WEB-14 to G-WEB-16. Private-mode header and budget cases (a wrong Origin, forwarded headers, an oversized sign-in body, session capacity) are plain session steps, planned for part 3.

- **G-WEB-1**: test_webui_delivery_boundaries.py: cancelled launch reaps the spawned child
- **G-WEB-14**: test_webui_owner_outcomes.py: waiting request not dispatched after the reader disconnects
- **G-WEB-15**: test_webui_owner_outcomes.py: drain failure after write → outcome_unknown
- **G-WEB-16**: test_webui_shutdown.py: cleanup releases receipts and downloads after an abnormal exit
- **G-WEB-3**: test_webui_private_proxy.py: parallel login requests share the budget
- **G-WEB-4**: test_webui_private_proxy.py: CLI rejects incomplete remote configuration (exit 2); test_webui_private_proxy.py: empty remote origin cannot select local mode; test_webui_private_proxy.py: selected key file and fixed loopback port
- **G-WEB-6**: test_webui_upload_bounds.py: cancelled handler keeps uploaded bytes until the owner finishes
- **G-WEB-7**: test_webui.py: stream reconnect, Stop and a saved manual retry through the host

### G-STOP: stopping live Builder and provider work

G-STOP-1 and G-STOP-2 are closed. G-STOP-3 needs the Builder held between two segments of one reply; planned with the G-FLT fault plan.

- **G-STOP-3**: test_alpha_f6e_owner_session_transport.py: 20 Stop after Builder segment completion keeps completed talk

### G-RSN: reasoning effort on real transports

G-RSN-2 and G-RSN-3 are left to the Friday installed-app check (see that section). G-RSN-1: the other transports' saved-session projections, not yet recorded.

- **G-RSN-1**: test_provider_session_transport_projection.py: each admitted transport has a safe saved-session projection (×transports ×roles); test_provider_session_transport_projection.py: native Gemini invents no reasoning capability; test_provider_session_transport_projection.py: native Gemini Builder history survives reopen

### G-DRF

- **G-DRF-2**: test_desktop_update_drafts.py: incompatible or duplicate-key file retained

### G-DSP

- **G-DSP-1**: test_alpha_f6e_owner_session_transport.py: 1 slow display read keeps navigation available

### G-GATE

- **G-GATE-2**: test_desktop_update_owner_gate.py: worker admitted before lease publication; admitted projection finishes first; test_alpha_f6e_owner_session_transport.py: 23 shutdown overtakes a DM attempt before lease publication; test_desktop_update_owner_lifecycle.py: a worker admitted before lease publication cannot be overtaken; test_desktop_update_owner_lifecycle.py: an admitted projection must finish before a restart reservation

### G-HLP

- **G-HLP-1**: test_desktop_update_helper_pipe.py: closed parent pipe keeps the handled helper exit (2)
- **G-HLP-2**: test_desktop_update_helper_pipe.py: a really locked application file gives the actionable error and retry (Windows)
- **G-HLP-3**: test_desktop_update_progress.py: missing presentation never acknowledges readiness or applies

### G-INST

- **G-INST-2**: test_desktop_update_installed.py: an attempt reuses authenticated downloads without copying installers; confirmed; second apply refused

### G-LNX

- **G-LNX-1**: test_linux_desktop_build.py: Linux file dialogs need no desktop helpers and never open in the bundle folder; test_linux_desktop_build.py: Linux error boxes cannot wait for the loop that draws them; test_linux_desktop_build.py: the desktop shell names the owner and private data folder per platform (0o700)

### G-PREP

- **G-PREP-1**: test_desktop_update_payload.py: previous prepared tree not overwritten → staging_exists

### G-REL

- **G-REL-1**: test_webui_packaging.py: packaged entry routes --webui to the CLI; test_webui_packaging.py: frozen host uses the bundled frontend; test_webui_packaging.py: WebUI assets explicit, unlisted siblings excluded

### G-RST

- **G-RST-1**: test_desktop_update_restart.py: copied data root or other app directory is not the selected copy

### G-STA

- **G-STA-1**: test_desktop_update_startup.py: owner refuses new work until native confirmation; no replay

### G-STO

- **G-STO-2**: test_desktop_update_storage.py: recovery ack temporary name stays under MAX_PATH

### G-TR

- **G-TR-1**: test_desktop_update_transport.py: cancellation interrupts a real buffered trickle; connection bound to cancel scope
- **G-TR-2**: test_desktop_update_transport.py: certificate and hostname verification kept
