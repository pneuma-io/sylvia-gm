# Lane 2 test audit: game engine

This audit covers the Python tests on lane 2's list (`test-audit/lane-2.txt`). Each test is grouped by the situation it checks and classified against the Rust port on `main`:

- **covered**: a named Rust test, vector or recording replays the same situation, and was read to confirm it.
- **n/a**: the situation cannot arise in the Rust build. The reason is given.
- **gap**: nothing checked the situation. Each gap found here was closed by a new check: vectors made from Python's own test inputs, or a Rust test against Python's recorded answers. Covered without evidence counts as a gap.

A group whose Rust code belongs to another lane is marked with that lane and was sent to it, copying the manager:

- what the owner keeps or refuses (persistence, reopen, retry, projections, fencing, idempotency) goes to lane 3;
- lane 1's ports go to lane 1.

A group with a covered part and a gap counts once, as a gap. Mixed rows name each part.

Lane 1 writes the rows for its 77 rules files on this list (lines 107–183), from the recordings below: `test_alpha_04_ruleset_neutral_package.py`, `test_combat_inventory_guard.py`, `test_gm_memory_casting_hotfix.py`, `test_launch_lite_safety.py`, `test_lite_panel_combat.py`, `test_lite_player_encounter_boundary.py`, `test_lite_public_first_aid.py`, `test_monster_pending_transition.py`, `test_native_followups.py`, `test_native_monk_advancement_contract.py`, `test_nested_runtime_bindings.py`, `test_retained_117.py`, `test_riichi_mahjong.py`, `test_riichi_progression.py`, `test_riichi_scoring.py`, `test_runtime_choice_sequences.py`, `test_saved_weapon_sets.py`, `test_side_decision_scope.py`, `test_srd_acrobatic_movement.py`, `test_srd_action_budget.py`, `test_srd_advancement.py`, `test_srd_attack_budget.py`, `test_srd_attack_conditions.py`, `test_srd_composite_damage_contract.py`, `test_srd_condition_spells.py`, `test_srd_creature_preparation.py`, `test_srd_creature_space_detours.py`, `test_srd_creature_space_elevation_routes.py`, `test_srd_creature_space_first_leg.py`, `test_srd_creature_space_owner.py`, `test_srd_creature_space_passages.py`, `test_srd_creature_space_review.py`, `test_srd_creature_space_terrain_routes.py`, `test_srd_disciplined_survivor.py`, `test_srd_equipment.py`, `test_srd_extended_casting.py`, `test_srd_falling.py`, `test_srd_initiative_recovery.py`, `test_srd_lite_combat_window_guarantee.py`, `test_srd_lite_defense_boundaries.py`, `test_srd_lite_defenses.py`, `test_srd_lite_foundation.py`, `test_srd_lite_insect_zone.py`, `test_srd_lite_launch_direct.py`, `test_srd_lite_locked_window_recovery.py`, `test_srd_lite_offensive_acquisition_incremental.py`, `test_srd_lite_progression_cantrips_c.py`, `test_srd_lite_ray_reactions.py`, `test_srd_lite_spare_dying_incremental.py`, `test_srd_lite_travel_support.py`, `test_srd_lite_true_strike_progression.py`, `test_srd_lite_utility_support.py`, `test_srd_martial_arts.py`, `test_srd_movement_preview_route.py`, `test_srd_npc_spell_casting.py`, `test_srd_opportunity_attacks.py`, `test_srd_public_spell_casting.py`, `test_srd_reaction_spells.py`, `test_srd_reaction_windows.py`, `test_srd_rest_lifecycle.py`, `test_srd_scene_relations.py`, `test_srd_second_wind.py`, `test_srd_self_restoration.py`, `test_srd_size_rank_contract.py`, `test_srd_spell_advancement.py`, `test_srd_spell_grant_uses.py`, `test_srd_spell_grants.py`, `test_srd_spell_materials.py`, `test_srd_spell_object_content.py`, `test_srd_spell_preparation.py`, `test_srd_spell_secondary_effects.py`, `test_srd_spell_wave3_information.py`, `test_srd_stunning_strike.py`, `test_srd_superior_defense.py`, `test_srd_unarmed_creatures.py`, `test_srd_wholeness_of_body.py`, `test_td_native_panel_repairs.py`.

## How the evidence was made

Python's tests ran once over the whole list (3,221 tests, all passing) with recorders loaded. A second pass covered the files added later and the tests whose runtime the first pass could not keep. Each recorder wraps one engine entry point wherever a loaded module holds it. It keeps every distinct input with the tests that reached it, and it never changes what a test sees. The generator then replays each input in the frozen Python, and a Rust test replays it against the port:

| Recording | Rust test | Cases | What one case is |
| --- | --- | --- | --- |
| `package_mechanic_runs` (sylvia-app) | `package_mechanic_runs.rs` | 5,760 | One context a package mechanic received: package, declaration, runtime, state, parameters, participants and choice. The whole outcome is compared, card and label included. This includes every action a test drives through the owner. Two outcomes whose geometry differs by C library are compared on Linux against Python's own Linux records (`package_mechanic_runs.linux-overrides.json`, recorded on boat.dev). |
| `spatial_runs.{windows,linux}` (sylvia-engine) | `spatial_runs.rs` | 10,097 | One scene, query or result admission, scene mutation or engine query, recorded on each platform (floats go through the C library). Linux was recorded on boat.dev. |
| `execution_runs` (sylvia-engine) | `execution_runs.rs` | 1,332 | A test's own `execute_tool` or `RulesetRuntime(...).execute_tool` call. Also a test's own `execute_effects` on a context of parameters and variables, made into a one-tool case. A fresh budget's limits are kept. |
| `tactical_surface_runs` (sylvia-app) | `tactical_surface_vectors.rs` | 755 | A tactical grid, coordinate map, piece table, segment preview or selection binding. |
| `player_action_check_runs` (sylvia-app) | `player_action_check_vectors.rs` | 335 | A player action check or preview. One preview whose path geometry differs by C library is compared on Linux against Python's Linux record (`player_action_check_runs.linux-overrides.json`). |
| `ruleset_validation_runs` (sylvia-engine) | `ruleset_validation_vectors.rs` | 50 | A document a test handed the validators itself. |
| `direct_projection_runs` (sylvia-app) | `direct_projection_runs.rs` | 166 | A test's own result card, activity label, card or label admission, shot cue or package admission. |

Where a recording could not reach a situation (a child process, a test stub, a private function), the audit added cases to the existing generators (`audit` cases in the execution, validation, package-runtime and surface-source vectors). It also added `spatial_bridge_sequences`, and `audit_cases.rs` for assertions that do not fit a vector.

Large runtimes a test edited (copies of SRD Lite or an older Lite package, over 2 MiB) are kept as a line patch of the shipped SRD Lite runtime. The replay rebuilds them, so no recorded context is left out for its size.

## Totals

| Files | Groups | Covered | n/a | Sent to another lane | Gaps found | Gaps closed | Gaps open |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 128 | 275 | 168 | 32 | 10 | 65 | 65 | 0 |

## Gaps still open

| File | Group | State |
| --- | --- | --- |
| (none) | | |

## Inputs the recordings could not keep

| Recording | Test (reason) | Calls | Where the situation is evidenced |
| --- | --- | ---: | --- |
| `spatial_runs` | `tests/test_public_zone_display_geometry.py::test_invalid_public_geometry_fails_closed_and_never_exposes_private_metadata[bad4]` | 1 | A NaN or infinite value, which JSON cannot hold. A non-finite spatial input reached through an expression is refused by both Python and Rust ("Finite number is required", handler audit cases); a card or shot cue projects from JSON, so it cannot meet one. |
| `spatial_runs` | `tests/test_spatial_area_volumes.py::test_invalid_query_shapes_fail_clearly[shape3]` | 2 | A NaN or infinite value, which JSON cannot hold. A non-finite spatial input reached through an expression is refused by both Python and Rust ("Finite number is required", handler audit cases); a card or shot cue projects from JSON, so it cannot meet one. |
| `spatial_runs` | `tests/test_spatial_area_volumes.py::test_invalid_query_shapes_fail_clearly[shape7]` | 2 | A NaN or infinite value, which JSON cannot hold. A non-finite spatial input reached through an expression is refused by both Python and Rust ("Finite number is required", handler audit cases); a card or shot cue projects from JSON, so it cannot meet one. |
| `spatial_runs` | `tests/test_spatial_body_proximity.py::test_invalid_physical_query_fails_clearly[changes2]` | 2 | A NaN or infinite value, which JSON cannot hold. A non-finite spatial input reached through an expression is refused by both Python and Rust ("Finite number is required", handler audit cases); a card or shot cue projects from JSON, so it cannot meet one. |
| `spatial_runs` | `tests/test_spatial_circle_overlap.py::test_invalid_query_is_rejected[patch2]` | 2 | A NaN or infinite value, which JSON cannot hold. A non-finite spatial input reached through an expression is refused by both Python and Rust ("Finite number is required", handler audit cases); a card or shot cue projects from JSON, so it cannot meet one. |
| `spatial_runs` | `tests/test_spatial_circle_routes.py::test_route_edge_cost_input_remains_closed_and_bounded[costs2]` | 2 | A NaN or infinite value, which JSON cannot hold. A non-finite spatial input reached through an expression is refused by both Python and Rust ("Finite number is required", handler audit cases); a card or shot cue projects from JSON, so it cannot meet one. |
| `spatial_runs` | `tests/test_spatial_interface.py::test_scene_admission_rejects_invalid_authoritative_state[<lambda>-spatial_scene_invalid2]` | 1 | A NaN or infinite value, which JSON cannot hold. A non-finite spatial input reached through an expression is refused by both Python and Rust ("Finite number is required", handler audit cases); a card or shot cue projects from JSON, so it cannot meet one. |
| `spatial_runs` | `tests/test_spatial_prism_volumes.py::test_prism_rejects_invalid_or_ambiguous_geometry[changes7]` | 2 | A NaN or infinite value, which JSON cannot hold. A non-finite spatial input reached through an expression is refused by both Python and Rust ("Finite number is required", handler audit cases); a card or shot cue projects from JSON, so it cannot meet one. |
| `spatial_runs` | `tests/test_spatial_prism_volumes.py::test_prism_rejects_invalid_or_ambiguous_geometry[changes8]` | 2 | A NaN or infinite value, which JSON cannot hold. A non-finite spatial input reached through an expression is refused by both Python and Rust ("Finite number is required", handler audit cases); a card or shot cue projects from JSON, so it cannot meet one. |
| `spatial_runs` | `tests/test_srd_creature_space_numeric_boundaries.py::test_proof_key_normalization_cannot_admit_invalid_coordinates[-inf]` | 1 | A NaN or infinite value, which JSON cannot hold. A non-finite spatial input reached through an expression is refused by both Python and Rust ("Finite number is required", handler audit cases); a card or shot cue projects from JSON, so it cannot meet one. |
| `spatial_runs` | `tests/test_srd_creature_space_numeric_boundaries.py::test_proof_key_normalization_cannot_admit_invalid_coordinates[inf]` | 1 | A NaN or infinite value, which JSON cannot hold. A non-finite spatial input reached through an expression is refused by both Python and Rust ("Finite number is required", handler audit cases); a card or shot cue projects from JSON, so it cannot meet one. |
| `spatial_runs` | `tests/test_srd_creature_space_numeric_boundaries.py::test_proof_key_normalization_cannot_admit_invalid_coordinates[nan]` | 1 | A NaN or infinite value, which JSON cannot hold. A non-finite spatial input reached through an expression is refused by both Python and Rust ("Finite number is required", handler audit cases); a card or shot cue projects from JSON, so it cannot meet one. |
| `execution_runs` | `tests/test_alpha_f3_package_execution.py::test_condition_and_heal_mutations_refresh_same_action_entity_context (effects context)` | 3 | The test calls `execute_effects` on a context holding a bridge, entities or a budget, which a one-tool case cannot hold. Each such situation is a handler audit case: condition and heal refresh, state writes through parameter names, the operation budget, and the hidden shuffle before a choice (`execution_handlers_vectors`). |
| `execution_runs` | `tests/test_alpha_f3_package_execution.py::test_effect_operations_and_nested_tool_calls_are_bounded (effects context)` | 1 | The test calls `execute_effects` on a context holding a bridge, entities or a budget, which a one-tool case cannot hold. Each such situation is a handler audit case: condition and heal refresh, state writes through parameter names, the operation budget, and the hidden shuffle before a choice (`execution_handlers_vectors`). |
| `execution_runs` | `tests/test_alpha_f3_package_execution.py::test_effect_state_writes_resolve_entity_parameter_names (effects context)` | 1 | The test calls `execute_effects` on a context holding a bridge, entities or a budget, which a one-tool case cannot hold. Each such situation is a handler audit case: condition and heal refresh, state writes through parameter names, the operation budget, and the hidden shuffle before a choice (`execution_handlers_vectors`). |
| `execution_runs` | `tests/test_movement_card_composition.py::test_daggers_movement_card_survives_guardian_rows (procedures)` | 7 | The test wraps the package mechanic's own `execute_tool` with an observer; these calls are the mechanic's, and the mechanic's contexts from the same test are replayed whole in `package_mechanic_runs`. |
| `execution_runs` | `tests/test_native_followups.py::test_alter_self_change_uses_actual_saved_source (procedures)` | 4 | The test wraps the package mechanic's own `execute_tool` with an observer; these calls are the mechanic's, and the mechanic's contexts from the same test are replayed whole in `package_mechanic_runs`. |
| `execution_runs` | `tests/test_native_followups.py::test_animals_actual_beast_communication_and_dismissal (procedures)` | 4 | The test wraps the package mechanic's own `execute_tool` with an observer; these calls are the mechanic's, and the mechanic's contexts from the same test are replayed whole in `package_mechanic_runs`. |
| `execution_runs` | `tests/test_native_followups.py::test_darkvision_saved_source_dismissal (procedures)` | 2 | The test wraps the package mechanic's own `execute_tool` with an observer; these calls are the mechanic's, and the mechanic's contexts from the same test are replayed whole in `package_mechanic_runs`. |
| `execution_runs` | `tests/test_native_followups.py::test_sleep_shake_ends_actual_source_and_spends_action (procedures)` | 4 | The test wraps the package mechanic's own `execute_tool` with an observer; these calls are the mechanic's, and the mechanic's contexts from the same test are replayed whole in `package_mechanic_runs`. |
| `execution_runs` | `tests/test_private_collections.py::test_hidden_shuffle_cannot_be_replayed_across_a_pending_choice (effects context)` | 1 | The test calls `execute_effects` on a context holding a bridge, entities or a budget, which a one-tool case cannot hold. Each such situation is a handler audit case: condition and heal refresh, state writes through parameter names, the operation budget, and the hidden shuffle before a choice (`execution_handlers_vectors`). |
| `execution_runs` | `tests/test_srd_lite_combat_scene_reentry.py::test_coordinate_movement_rejects_exploration_before_scene_reads_or_costs[move_srd_scene_creature] (no nested executor)` | 1 | The test runs movement roots with no nested executor, a configuration only a test can make (the package path always supplies one; Rust has no such mode). The refusal it checks is the package's own, replayed in the SRD movement contexts of `package_mechanic_runs`. |
| `execution_runs` | `tests/test_srd_lite_combat_scene_reentry.py::test_coordinate_movement_rejects_exploration_before_scene_reads_or_costs[move_srd_scene_creature_node] (no nested executor)` | 1 | The test runs movement roots with no nested executor, a configuration only a test can make (the package path always supplies one; Rust has no such mode). The refusal it checks is the package's own, replayed in the SRD movement contexts of `package_mechanic_runs`. |
| `execution_runs` | `tests/test_srd_lite_fire_storm_origin_placement.py::test_staged_unseen_fire_origin_preserves_intent_and_actual_receipt (procedures)` | 4 | The test wraps the package mechanic's own `execute_tool` with an observer; these calls are the mechanic's, and the mechanic's contexts from the same test are replayed whole in `package_mechanic_runs`. |
| `execution_runs` | `tests/test_srd_lite_healing_widget_transport.py::test_committed_native_healing_totals_form_a_valid_card (effects parameters)` | 1 | The test's frame passes parameters whose names start with `_`, which a tool parameter cannot carry. The same restore and pool effects run for real in the healing contexts of `package_mechanic_runs`. |
| `execution_runs` | `tests/test_srd_lite_healing_widget_transport.py::test_original_d8_faces_and_native_totals_survive_final_cast_transport[-2-26] (effects parameters)` | 1 | The test's frame passes parameters whose names start with `_`, which a tool parameter cannot carry. The same restore and pool effects run for real in the healing contexts of `package_mechanic_runs`. |
| `execution_runs` | `tests/test_srd_lite_healing_widget_transport.py::test_original_d8_faces_and_native_totals_survive_final_cast_transport[0-28] (effects parameters)` | 1 | The test's frame passes parameters whose names start with `_`, which a tool parameter cannot carry. The same restore and pool effects run for real in the healing contexts of `package_mechanic_runs`. |
| `execution_runs` | `tests/test_srd_lite_healing_widget_transport.py::test_original_d8_faces_and_native_totals_survive_final_cast_transport[4-32] (effects parameters)` | 1 | The test's frame passes parameters whose names start with `_`, which a tool parameter cannot carry. The same restore and pool effects run for real in the healing contexts of `package_mechanic_runs`. |
| `execution_runs` | `tests/test_srd_lite_sunburst_origin.py::test_staged_unseen_sunburst_uses_actual_sphere_and_receipt (procedures)` | 4 | The test wraps the package mechanic's own `execute_tool` with an observer; these calls are the mechanic's, and the mechanic's contexts from the same test are replayed whole in `package_mechanic_runs`. |
| `execution_runs` | `tests/test_sunburst_repeat_followup.py::test_successful_sunburst_repeat_save_removes_its_actual_blindness_source (procedures)` | 19 | The test wraps the package mechanic's own `execute_tool` with an observer; these calls are the mechanic's, and the mechanic's contexts from the same test are replayed whole in `package_mechanic_runs`. |
| `direct_projection_runs` | `tests/test_result_cards.py::test_invalid_or_nonpublic_card_values_fall_back[nan]` | 1 | A NaN or infinite value, which JSON cannot hold. A non-finite spatial input reached through an expression is refused by both Python and Rust ("Finite number is required", handler audit cases); a card or shot cue projects from JSON, so it cannot meet one. |
| `direct_projection_runs` | `tests/test_shot_effects.py::test_malformed_presentations_are_rejected[change0]` | 1 | A NaN or infinite value, which JSON cannot hold. A non-finite spatial input reached through an expression is refused by both Python and Rust ("Finite number is required", handler audit cases); a card or shot cue projects from JSON, so it cannot meet one. |

## Checks added by this audit

- **New recordings and their Rust tests:** `package_mechanic_runs`, `spatial_runs` (both platforms), `execution_runs`, `tactical_surface_runs`, `player_action_check_runs`, `ruleset_validation_runs`, `direct_projection_runs`, `spatial_bridge_sequences`.
- **New Rust test file:** `crates/sylvia-engine/tests/audit_cases.rs`:
  - range and procedure details survive loading;
  - omitted defaults load the same tools;
  - no Ruleset vocabulary in the spatial module;
  - the negative-axis-corner ray;
  - the practical path bound.
- **New unit test:** `package_runtime::parse_cache_tests::procedure_step_checks_apply_only_to_authoring_admission`.
- **The execution harness now:**
  - takes a case's fresh budget (`[max_operations, max_call_depth, preflight_only]`);
  - runs with no state bridge on the caller's own combat;
  - takes per-case namespaces, participants and named documents.
- **Extended vectors:**
  - execution handlers (`audit` cases) and procedures (`procedure_audit`);
  - ruleset validation (authoring shape, procedure failures, spatial admission, pooled declarations);
  - package runtime (authoring-shape diagnostics, loader cases, the execution parse of every case, model and control cases);
  - surface sources (keyed values with zero and negative numbers).

No Rust behaviour changed: every recorded input already answered as Python does.

## Sent to other lanes

- **Lane 3 (owner side):** OWNER-L3-1 to OWNER-L3-8, listed in the rows that name them. Also `test_runtime_payload_cache.py` (the authority's caches), which is proposed for reassignment.
- **Lane 1 (its ports):** LANE1-1 to LANE1-5: schema admission's `duplicate_items`, content shapes, `validate_json_schema` descriptions, manifest and surface admission, and library selection and party materialization.


## Per file

## test_alpha_04_ruleset_neutral_runtime.py (10 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| An ability-free Ruleset with independent skills, and a declared stat without generation or modifier mechanics, are accepted by the model (2) | covered + gap (closed) / n/a | Model acceptance (`RulesetFile.model_validate` plus its error-severity `validate()` issues, which admission uses): `package_runtime_vectors` `models`, replayed by `ruleset_file_model_matches_python`; added the test's two documents, with and without `meta`. n/a: the field defaults read from the Python model object, the warning-severity issues and `modifier_for` have no production caller in Python (admission reads only error issues), so Rust has no such API. |
| Executable YAML needs only neutral metadata; model tool availability, `model_behavior` values and state predicates validate neutrally (2) | gap (closed) | `ruleset_validation_runs` (new): every document these tests hand `validate_ruleset` themselves (29 document–test pairs from this file), replayed by `recorded_test_documents_validate_as_python`. `RulesetRuntime(...).model_tool_names` is n/a: no production caller in Python (the `_runtime.py` ledger row ports only the properties the package path reads). |
| State-bound model parameters fail closed (`from_state` outside `state.*`/`combat.*`; both `from_state` and `default`) (1 (2 cases)) | gap (closed) | `ruleset_validation_runs`. |
| Every effect handler is either neutral or compatibility, and the named handlers sit in the right set (1) | covered | `ruleset_validation_vectors` `declarations` (`NEUTRAL_EFFECT_HANDLERS`, `COMPATIBILITY_EFFECT_HANDLERS`), replayed by `declarations_match_python`. |
| A required definition lookup with an exact selector runs package-owned variants (`amplify` → 6, `mask` → 7) (1) | gap (closed) | Admission: `ruleset_validation_runs`. Execution: `execution_runs` now follows `RulesetRuntime(...).execute_tool` calls from tests; both runs (`amplify`, `mask`) are kept and replay. |
| Required definition lookup admission fails closed (15 mutations), with no nested or null bypass (3 mutations) (2 (18 cases)) | gap (closed) | `ruleset_validation_runs` (each mutated document). |
| A required lookup on a missing table fails at runtime with the exact error (1) | gap (closed) | `execution_runs` (the `RulesetRuntime` call with the table removed), replayed by `recorded_tool_calls_execute_as_python`. |

## test_alpha_f3_package_execution.py (23 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| An admitted runtime materializes, executes and reopens without registration (1) | covered / lane 3 (owner) | The mechanic: `package_mechanic_runs` (contexts from this file). The owner's catalog after reopen and the committed revisions: asked of lane 3 (OWNER-L3-3). |
| A package choice reservation is durable, replayable and fences the campaign; a pending choice survives export and recovery (2) | covered / lane 3 (owner) | The suspension and the resumed mechanic: `package_mechanic_runs`; suspend and resume through `execute_tool`: `execution_runs` (`test_rules_neutral_choice_suspends...`). The receipt, projection, fencing codes, idempotency, reopen, export and recovery: asked of lane 3 (OWNER-L3-4). |
| List constraints are public in the catalog schema and refused with exact issues (1) | covered + gap → lane 1 / lane 3 (owner) | The schema: `catalog_tool_vectors` and `package_runtime_vectors` (`minItems`, `maxItems`, `uniqueItems`, `x-sylvia-gm-reference`). The issues: `schema_admission_vectors` has `too_few_items` and `too_many_items` but no `duplicate_items`: asked of lane 1 (LANE1-1: closed by lane 1 in bd0ff263 (`schema_admission_vectors` explicit cases, `duplicate_items` included; lane 1's part 3 PR)). The `CommandRejected` mapping and unchanged snapshot: lane 3 (OWNER-L3-5). |
| List constraint declarations fail closed (5 mutations) (1 (5 cases)) | gap (closed) | `ruleset_validation_runs` (each document). |
| Runtime entity lists enforce type, cardinality and uniqueness, with no bypass when `resolve` is missing (1) | covered | `execution_runs` (6 calls from this test), replayed by `recorded_tool_calls_execute_as_python`. |
| A declared tool without runtime bytes is unavailable; invalid bytes and an unresolved trigger are refused before publication (3) | covered + lane 3 (owner) | Admission: `package_runtime_vectors` (a parameter type differing from the manifest declaration, "tool does not match its manifest", 27 cases; a `trigger` effect with no procedure, the trigger-link cases). The empty catalog, `tool_unavailable` and `package_runtime_invalid` codes: lane 3 (OWNER-L3-5). |
| Dynamic mapping index in expressions (`target.saving_throws[ability]`, `target.relationships[person].affection`) (1) | gap (closed) | `expression_eval_vectors` has name subscripts only as edge cases (`_d[true]`, `_l[_nan]`). Added a handler audit case with the test's entity: both reads, plus a missing key (literal-text fallback). |
| The validator matches the handler registry; neutral `on_*` triggers pass, malformed ones fail (1) | covered + gap (closed) | `ruleset_validation_vectors` `declarations` (`VALID_EFFECT_KEYS`); the test's documents: `ruleset_validation_runs`. |
| Effect metadata order is irrelevant; two handlers in one effect are refused (1) | gap (closed) | Execution: a `procedure_audit`-style handler audit case with `store_as` written before `dice`. Refusal: `ruleset_validation_runs`. |
| A rules-neutral choice suspends and resumes a nested tool deterministically; malformed choice declarations fail closed (5) | covered + gap (closed) | `execution_runs` (the suspend and the resume). Declarations: `ruleset_validation_runs` (4 documents). |
| Condition and heal effects refresh the same action's entity snapshot; state writes resolve entity parameter names (2) | gap (closed) | The tests call `execute_effects` on a prepared context; added the same effects as handler audit cases (a tool whose `target` resolves the entity), with the tests' states. |
| Resolved entities and an empty combat refresh after nested mutations; reference parameters with the same id keep distinct snapshots; typed mutable literals are fresh per execution (3) | covered | `execution_runs` (3, 1 and 2 calls from these tests). |
| Operations and nested calls are bounded (1) | gap (closed) | The recorder skipped the test's non-default budgets; the harness now takes a fresh budget's limits (`budget` in a case, `exec_common`). Added the for_each under `[5, 3]` ("operation budget exceeded"), the exporting call and the recursive call under `[100, 3]` ("call depth exceeded"); the recording keeps the test's own calls on its next pass. |
| The HP bridge leaves life state to the Ruleset (1) | gap (closed) | Handler audit case: `apply_damage` 4 then `heal` 3 on `hp 2, temp_hp 1, is_alive "ruleset-owned"`; Python and Rust agree that `temp_hp` and `is_alive` stay as they were. |
| Seeded tool rolls keep independent sequences across threads (1) | n/a | Python's context-variable dice; in Rust every execution owns its `Dice`, so there is no shared stream. The seeded sequences themselves: `dice_vectors`. |
| Seeded tool rolls respect an existing dice source (1) | covered | `roll_source.rs::a_seeded_tool_keeps_the_scripted_source`. |

## test_coordinate_occupied_space.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The declared size category sets the occupied-space diameter without moving the body; a missing or unsupported size is an explicit unknown; private actor fields are never projected (12) | covered | `tactical_surface_runs` (`coordinate`, with the `occupied_space` declaration, one per rank and per unsupported value). |

## test_exploration_created_actors_1020.py (17 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Created-actor birth, admission and retirement through the built tools: scene-free birth records fiction only; a dragon birth fails before any change; full-body admission keeps the paid actor and links; forged sizes, outside or occupied placements fail before the proxy mark (13) | covered | `execution_runs`: the tests' own `execute_tool` calls on the bound tools (2, 5, 2 and 4), replayed by `recorded_tool_calls_execute_as_python`. |
| Life Bond facts: the current single-use fact uses the real gain; missing, stale or mismatched facts reject before healing; combat ignores the fiction fact (8) | covered | `execution_runs` (9, 4 and 2 calls). The receipt card these tests project: `direct_projection_runs`. |
| Steed receipt and retirement: exploration keeps the native lifecycle; a pending fiction retirement ignores stale coordinates; absent-scene retirement and return use the saved source; an unplaced steed with carried items fails before any change; object merge keeps the created-actor choices (7) | covered | `execution_runs` (2, 1, 4, 1 and 1 calls). |
| The binding script keeps combat placement and stat installers, writes only private or owned state, emits expressions within the 500-character parser limit, refuses source drift without partial changes, and declares the public fact and creation intents (5) | n/a | Tests `scripts/srd_lite_exploration_created_actors.py`, the Python tooling that builds SRD Lite's runtime; the port reads the built runtime. The emitted expressions are parsed by Rust when it loads that runtime (`package_runtime_vectors` shipped SRD Lite case). |

## test_expression_evaluation_cache.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A repeated expression parses once and still reads each new context (1) | covered | `sylvia-engine` `expr::text_cache` tests `a_hit_computes_nothing` (the second call computes nothing) and `expr/eval.rs`'s `EVALUATION_EXPRESSIONS` (#506), and `expression_eval_vectors` for the values. The cache changes no result. |
| Mutating a public AST does not change later evaluations (1) | n/a | Python object aliasing. Rust's `parse_expression` returns an owned `Node`, and evaluation shares an immutable `Arc<Node>`: no caller can mutate a cached tree. |
| Invalid expressions keep the parser's limits and are not cached (4) | covered | `expression_parse_vectors` edges: unsafe calls (`eval(1)`, `foo(1)`), the length limit (500 and 501 characters), nesting past depth 20 (11 parentheses, 25 `not`, 25 `-`) and incomplete input; `text_cache::an_error_is_not_kept`. The test's own four texts are added to the edges (GAP-CLOSE: parse edges). |
| The cache is bounded (1) | covered | `text_cache::the_least_recent_entry_goes_first` (the bound and eviction); both caches are `TextCache::new(1024)`. |
| Repeated validation reports each error at its own location, and a valid condition does not excuse an invalid effect (1) | covered | `ruleset_validation_vectors`: 14 effect lists with errors at both effect 0 and effect 1, and condition syntax errors at effect 1 (`character_validation`, `observe_srd_feast_consumer`); only successes are cached (`text_cache::an_error_is_not_kept`). |

## test_followup_roll_widgets_983.py (7 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The form card shows every attack face and the original damage; a miss has no invented damage widget (2) | gap (closed) | `direct_projection_runs` (4 projections from these tests). |
| The build script adds feedback without changing dice, damage and cost calls; the cloud receipt gains one equation; fear and sleep forward the existing save row; drift fails with no partial change (4) | n/a | Tests `scripts/srd_lite_followup_roll_widgets.py`, the Python tooling that builds SRD Lite's runtime; the port reads the built runtime and does not replace the script. |
| The real DSL keeps the recorded faces after the adjusted total changes (1) | covered | `execution_runs`: the test's `RulesetRuntime(...).execute_tool` call, recorded since the recorder follows `RulesetRuntime` calls from tests. |

## test_map_card_content_definitions.py (7 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The spatial scene example passes the content shape and scene admission; admission refuses undeclared and wrongly typed fields with exact paths (4) | covered (admission) / lane 1 (shape) | Admission: `spatial_runs` (the example and the three mutated scenes, recorded from these tests). `validate_content_shape` is lane 1's port: LANE1-2: closed by lane 1 in bd0ff263 (`content_vectors`, the tests' own mutations; lane 1's part 3 PR). |
| The result card example passes the shape and resolves public values; context rules stay with the projection (a `state.*` path projects no card) (2) | covered (projection) / lane 1 (shape) | Projection: `direct_projection_runs` (new; both calls from these tests), replayed by `recorded_test_projections_match_python`. Shape: LANE1-2: closed by lane 1 in bd0ff263 (`content_vectors`, the tests' own mutations; lane 1's part 3 PR). |
| The result card shape reports closed and typed field errors at exact paths (1 (3 cases)) | lane 1 | LANE1-2: closed by lane 1 in bd0ff263 (`content_vectors`, the tests' own mutations; lane 1's part 3 PR). |
| The tactical grid source example passes the shape, scene admission and projection; its authoring shape refuses unprojected fields (2 (4 cases)) | covered (admission, projection) / lane 1 (shape) | `spatial_runs` (the scene) and `tactical_surface_runs` (`grid`, the projection). Shape: LANE1-2: closed by lane 1 in bd0ff263 (`content_vectors`, the tests' own mutations; lane 1's part 3 PR). |

## test_map_segment_preview.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Distinct body references bind to the saved actor and target; an ambiguous target reference refuses instead of choosing (2) | covered | `tactical_surface_runs`: the tests' `coordinate` projections and `tactical` resolutions, refusals included. |
| The segment preview is exact, safe and read-only (1) | covered | `tactical_surface_runs` (`segment`). Read-only: Rust's `segment_preview` takes the scene by shared reference. |

## test_movement_card_composition.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Cloud of Daggers keeps its damage rows when Guardian shares the movement card (1) | covered | `package_mechanic_runs`: the cast, turn and movement contexts from this test, whose replayed outcomes include the saved result card. |

## test_overlay_movement_inert_1005.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The package's movement-cost owner gives the same cost with and without the cloud and web display zones (1) | covered | `execution_runs`: the test's three `execute_tool` calls on the built movement and overlay tools (with and without the display zones), replayed by `recorded_tool_calls_execute_as_python`. |

## test_package_runtime_loading.py (10 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The shape check runs on the source and on the expanded parameter references (both modes) (2) | covered | `package_runtime_vectors`: the expanded runtime passes the graph check and fails the shape check, by depth (57–60 levels) and by nodes (40 and 60 uses of an 11,000-node declaration). Since this audit every case also records the execution parse (below). In Rust `load_runtime` calls `validate_shape` on the source, then `resolve_parameter_declarations_with` calls it on the expanded document (`package_runtime.rs`). |
| Expanded references spend the full node budget; a refusal caches nothing (both modes) (2) | covered | The same `package_runtime_vectors` width cases ("too many nodes"). Nothing cached on failure: `cached_parse` inserts only an `Ok` parse (`package_runtime.rs`). The test's lowered `_MAX_RUNTIME_NODES` is a monkeypatch of a constant. |
| One parse per exact bytes; a second call returns the same parse (both modes) (2) | covered | Rust unit tests `package_runtime::parse_cache_tests::equal_bytes_reuse_the_parse`, `a_shared_runtime_is_kept_as_the_callers_own_allocation`. Counting `yaml.load` calls is Python instrumentation. |
| Execution reuses an authoring parse; never the reverse; a changed byte or another package id is a new parse (1) | covered | Rust unit tests `validation_fills_the_authoring_entry_and_execution_takes_it`, `an_authoring_parse_never_takes_an_execution_entry` (duplicate key loads for execution, refused for authoring), `different_runtimes_of_the_same_length_never_share_an_entry`, `the_package_id_is_part_of_the_key` ("does not match"). |
| `validate_ruleset_data` equals `validate_ruleset(text)` and does not change its input (2) | covered / n/a | `ruleset_validation_vectors` records both entry points for every case up to 10,000 characters, valid and invalid (`unknown_operation`-style handlers in the mutation corpus). Not changing the input is n/a: Rust takes `&Data`. |
| `!!python/object` tags are refused as invalid YAML (both modes) (2) | gap (closed) | `package_runtime_vectors` had `!!python/name:os.system` for admission only. Added the test's `!!python/object:builtins.dict` loader case, and every case now records the execution parse too (`package_tool_description`, `_parse_runtime(authoring=False)`), replayed in `every_case_validates_as_python`. |
| Authored merges are kept; a duplicate key is refused at admission (1) | covered | `package_runtime_vectors` loader edges: `<<: *b` with an override, a repeated `<<`, duplicate keys in block and flow style (admission), and now the execution outcome of each. |
| Merge expansion is bounded before mappings are built (both modes) (2) | covered + gap (closed) | `package_runtime_vectors`: merges past the 25,000-member bound, the alias "billion laughs"; `yaml_bounds_vectors` (graph check before construction). Added the test's eleven doubled merges, now with both modes. |
| A recursive merge is refused (both modes) (2) | covered + gap (closed) | `package_runtime_vectors`: `a: &a [*a]`, `a: &a {b: *a}`. Added `definitions: &loop {<<: *loop}`, both modes. |
| Tool private data (config, definitions) is copied once per mechanic, shared across that mechanic's executions and isolated from the parse and other mechanics (1) | n/a | Python aliasing (lazy `deepcopy` and object identity). In Rust `ToolHost::ruleset_config` and `definitions` hand out `&Value` (no interior mutability), so no execution can change them. The executions themselves: `package_mechanic_runs` (contexts from this file). |

## test_player_action_preflight.py (4 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A deterministic preflight refuses dice, shuffle, random tables, spatial mutation, choices, publishing and participant writes, even in a nested call, before any roll or write (1 (7 cases)) | gap (closed) | No vector ran a preflight-only budget. The execution harness now takes `[max_operations, max_call_depth, preflight_only]`; added the seven effects behind a nested `call` under a preflight budget (handler audit cases): Python and Rust both refuse with "This effect is unavailable during a deterministic preflight" and write nothing. |
| A deterministic projection writes only the disposable bridge (1) | gap (closed) / n/a | The write under a preflight budget: a handler audit case (`set` through a nested call is allowed and lands in the bridge's mutations). The caller's dict staying unchanged is Python aliasing: Rust's bridge owns its copy of the state. |
| An invalid preflight declaration fails closed (1 (4 cases)) | covered + gap (closed) | `package_runtime_vectors` `controls` (`player_controls_parse_as_python`) had `[None]` only; added `"tool"`, `["bad name"]` and five names. |
| Player scene reads and queries share visibility, before and after disposable writes; a full bridge sees every entity (1) | covered | `PlayerViewBridge` (`package_mechanic.rs`) reads through `player_known_spatial_scene`, checked against Python by `player_known_scenes_as_python`, and the checks Python's tests made through the player view are replayed by `player_action_check_runs`. |

## test_private_collections.py (4 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The collection functions keep their inputs, and refuse unbounded or invalid work (`without`, `replaced`, `joined`, `occurrences`, `portion`, `indices`, `total`) (1) | covered | `expression_eval_vectors`: 330–390 calls of each function, including bound refusals (`indices(1024)` and past it, `total(true)`, negative and out-of-range indexes, absent members), replayed by `expression_eval_vectors.rs`. |
| Multiset `partitions` is exact and deduplicates repeated group slots (1) | covered | `expression_eval_vectors`: 392 `partitions` calls (tuple and string patterns, empty and over-full hands), and the recorded Riichi evaluations in `expression_recorded_vectors` (real hands). |
| A hidden shuffle cannot be replayed across a pending choice (1) | covered | `execution_handlers_vectors`: the shuffle-then-`request_choice` case answers "Commit a hidden shuffle before requesting a ..." (`execution_handlers_vectors.rs`). |
| An owner-driven private deal: the receipt, its snapshot, a retry and a reopen (1) | covered / lane 3 (owner) | The mechanic: `package_mechanic_runs` (contexts from this file). The owner's receipt, retry and reopen: asked of lane 3 (OWNER-L3-1). |

## test_qa_lite_death_range.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Lite death and recovery (a fatal save, a natural twenty, stabilising over time) and ranged weapon costs and range refusals keep exact commits (4) | covered / lane 3 (owner) | The mechanics through an imported Lite campaign: `package_mechanic_runs` (contexts from this file). The durable commits and the closed archive: the owner (lane 3, OWNER-L3-3's class). |

## test_qa_lite_physical_range.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| An out-of-range target refuses a forged near distance; a fractional saved long range controls the real roll; NPC melee uses the saved range before spending the action (3) | covered / lane 3 (owner) | `package_mechanic_runs` (contexts from this file) and `spatial_runs`; the durable state: the owner (lane 3). |

## test_qa_lite_victory.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A real enemy defeat earns a durable victory (1) | covered / lane 3 (owner) | `package_mechanic_runs`; the durable victory: the owner (lane 3). |

## test_qa_lite_victory_boundaries.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Supported victory boundaries and enemy defeat (1) | covered / lane 3 (owner) | `package_mechanic_runs`; the durable state: the owner (lane 3). |

## test_result_presentation_completion.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Stable-recovery, freedom-escape and factual result cards keep the committed values, the recovery and the clock; the saved case reopens to the same snapshot and replays the same receipt (5) | covered / lane 3 (owner) | The actions and their cards: `package_mechanic_runs` (contexts from this file). The reopen and replay through `ImportedCase`: the owner (lane 3, already asked as OWNER-L3-3/4's reopen-and-replay class). |
| Compacting `default: null` and empty parameter lists keeps the loaded tools (2) | n/a / gap (closed) | The compaction is `scripts/srd_runtime_defaults.py` (Python tooling, n/a). That the loader treats the omitted forms as the written ones is the new `audit_cases.rs::omitted_null_defaults_and_empty_parameter_lists_load_the_same_tools`. |

## test_retained_area_feedback_986.py (12 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Retained area refresh through the real DSL: a cloud zone is public, inert and keeps its sources; its boundary is a labelled clipped extent; ended, expired, unknown and other-map areas are removed; removed sources and omitted knowledge leave no stale zones; web cells project the actual geometry and drop burned or old cells (10) | covered | `execution_runs`: the refresh calls (2, 3, 8, 3 and 2), replayed by `recorded_tool_calls_execute_as_python`. The coordinate map projection of the result: `tactical_surface_runs` (`coordinate`). |
| The real DSL's insect rows project the recorded faces and keep applied damage separate (1) | covered + gap (closed) | The execution: `execution_runs`. The card: `direct_projection_runs`, from the test's context converted as the mechanic converts it before projecting (`_json_safe`). |
| The binding scripts route known intent to normal, deferred and staged casts; keep the native receipt and rolls; clear conditional child rows; forward insect cards across cast, movement and turn boundaries; refuse drift atomically (6) | n/a | Tests `scripts/srd_lite_retained_area_map.py` and the insect binder, Python tooling that builds SRD Lite's runtime; the port reads the built runtime. |

## test_retained_scene_area_1132.py (10 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Known scene spheres, fog, sleet and truth areas: the refresh keeps sources and projects the saved geometry without exposing hidden casters or outcomes; omitted knowledge keeps old hidden sources; replacement, expiry and retired sources remove only their own overlay; the post-commit stamp projects only selected intent (16) | covered | The refresh runs through the 986 file's `_execute` helper: `execution_runs` (42 calls, recorded through the helper). The map projection: `tactical_surface_runs` (`coordinate`). |
| A truth dispatch drift fails atomically without changing installed memory owners (1) | n/a | Tests the binding script (`scripts/srd_lite_retained_area_map.py`); Python build tooling. |

## test_riichi_tile_display.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The gameplay and scoring families keep their accepted digests (1) | n/a | Tests `scripts/build_riichi_ruleset.py`'s source against fixed digests: Python build tooling for the bundled package, which Rust reads as built. |
| Chi uses the called tile's source and marks it in the pond; the riichi marker and drawn tile survive the owner's projection; concealed, open and added kans show the right backs, faces and stacks (6) | covered + covered | The Riichi actions: `package_mechanic_runs` (contexts from this file). The table projection: `tactical_surface_runs` (`piece_table` calls). |

## test_ruleset_expression_collections.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| `merge` keeps unmodified members and does not change its inputs (1) | covered | `expression_recorded_vectors`: 55 successful `merge` evaluations from SRD Lite's own tests (`merge(_choice, _row)`, `merge(_defaults, participant)`), compared key-order exact (`expression_recorded_vectors.rs`). Rust evaluates over cloned values, so an input cannot change. |
| `merge` refuses non-objects and the wrong number of arguments (1 (4 cases)) | covered | `expression_eval_vectors`: `merge` with strings, numbers and lists, and with one and three arguments, each with Python's `ExpressionError` text. |
| A creation calculation can guard an optional choice before indexing it (1 (3 cases)) | covered (lane 1) | `materialize_initial_character_state` is lane 1's port: `character_state_vectors` `guarded index` (the declaration and its three inputs; bonuses 0, 0 and 7), lane 1 commit d0258edd. |
| `len` of an object and a string (1 (2 cases)) | covered | `expression_eval_vectors`: `len(_d)` = 4, `len(_s)` = 3. |
| `len` refuses null, booleans, numbers and the wrong number of arguments (1 (5 cases)) | covered | `expression_eval_vectors`: `len(null)`, `len(true)`, `len(count)`, `len()` and `len(flag, 1)`, each with Python's text. |

## test_ruleset_modifier_evaluation.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| `RulesetFile.modifier_for` evaluates declared formulas, and refuses hostile or invalid ones (2 (9 cases)) | n/a | A retired helper: only Python's tests call `RulesetFile.get_ability` and `modifier_for` (lane 2 ledger, `ruleset/schema.py` row, #508). Its arithmetic and refusals are the evaluator's, covered by `expression_eval_vectors` (`//`, `floor`, `%` by zero, dunder access refused). |

## test_runtime_authoring_shape.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Admission refuses unknown procedure steps (`nested_call`, an `eval(...)` condition) at `$.procedures.ready.steps`; the execution load of the same bytes keeps them (1 (2 cases)) | gap (closed) | Added both steps to `ruleset_validation_vectors` (shape and validation results) and `package_runtime_vectors` (admission diagnostics). The execution-load half is the new unit test `package_runtime::parse_cache_tests::procedure_step_checks_apply_only_to_authoring_admission`. |
| Admission refuses unknown effect fields with their exact diagnostic paths (`.set.guess`, `.on_true[0].increment.quietly`, `.ignored`, `.log`, `.dice.count`) (1 (5 cases)) | gap (closed) | The mutation corpus adds unknown keys generally, but not these. Added the five effects to `ruleset_validation_vectors` (shape errors with paths) and `package_runtime_vectors` (`validate_package_runtime` diagnostics). |
| The served runtime definition has the real grammar (`maximum_characters` 500) and its executable example validates (1) | covered + gap (closed) | The definition: `content_vectors` records a SHA-256 of every `get_content_definition(name)`, `package_runtime` included (with its procedural definition), replayed by `content_vectors.rs`. Added `VALID_EXECUTABLE_EXAMPLE` as a `ruleset_validation_vectors` case. |

## test_runtime_choices.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A computed choice suspends, resumes only with the same options, and a changed option list refuses a stale answer without consuming it (1) | covered | `execution_runs`: the test's three calls (suspend, resume, stale), replayed with their choice control; the record compares the suspension request, the result and the control's `consumed` and replay count (`execution_runs.rs`). |
| Invalid computed options (none, one, duplicate ids, a bad id, an empty label, 17 options) fail before suspending (1 (6 cases)) | covered | `execution_runs`: all six calls (`effect_execution` failures with Python's text). |
| A sequence refuses a changed prior request before consuming the current answer (1) | covered | `execution_runs`: the call with `prior_answers`; the control record shows 0 replayed answers and nothing consumed. |

## test_runtime_collections.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| List operations (`list_push`, `list_pop`, `set`) on a list taken from a dice roll's immutable results, without changing the roll (1) | gap (closed) | Added the test's own tool to `execution_handlers_vectors` (`AUDIT_CASES` in `generate_execution_vectors.py`, `audit: test_runtime_collections::test_list_operations_preserve_immutable_saved_members`), replayed by `execution_handlers_vectors.rs`. |
| `for_each` over a dice roll's results sums the faces without changing the roll (1) | gap (closed) | Same, `audit: ...test_for_each_consumes_actual_dice_results_without_mutating_the_roll`. |

## test_runtime_disk_cache.py (6 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The opt-in disk cache of admitted runtimes: warm load, keys, corruption, version, failed admission, disabled and failed writes (6) | n/a | `application/_runtime_cache.py`, a test-run cache only `SYLVIA_RUNTIME_CACHE_DIR` turns on; the product never sets it. Retired in lane 2's ledger (no Rust counterpart). |

## test_runtime_entity_creation.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Creation stays in its package's namespace and never replaces an existing entity (1) | covered | `execution_runs`: both calls, the second with the bridge's state on entry (the entity the test changed between them); the record compares the "already exists" refusal and the mutations. The other package's entity is outside the bridge's namespace in Python and Rust alike. |
| A reserved or participant identity cannot be created (1 (6 cases)) | covered | `execution_runs`: all six calls, each with no mutation or participant mutation. |

## test_runtime_entity_snapshots.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| After `heal`, `apply_damage`, `apply_condition` or `remove_condition`, later effects and every parameter alias of the entity read its new value (1 (4 cases)) | gap (closed) | Added the test's four tools as audit cases (`audit: test_runtime_entity_snapshots::...[heal]`, `[apply_damage]`, `[apply_condition]`, `[remove_condition]`, states `audit-unit` and `audit-unit-marked`), each reading the field through `target` and `same_target`; `execution_handlers_vectors.rs` compares the result context and the entity mutation. |

## test_runtime_initiative_results.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Initiative keeps the roll and the declared labels and modifiers beside the ordered totals (1 (2 cases)) | covered + gap (closed) | `execution_procedures_vectors`: 618 `initiative` effects (190 with `label_field`, 204 with `modifier_field`; `d20`, `d20 + 2`). Added the test's `2d6 + 2` with both fields as an audit case (state `audit-initiative`). The test's later change to an entity is Python aliasing. |
| A fixed initiative invents no dice (1) | covered + gap (closed) | `execution_procedures_vectors` (`5`); the audit case adds the test's `7`. |

## test_runtime_nested_rejections.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A nested failure keeps its kind across two calls (a rule check stays a precondition with its message; an unknown effect stays an execution fault) (1 (2 cases)) | covered | `execution_runs`: both calls; the replay's nested executor runs `middle` and `leaf`; the record compares the failure kind, the error and the empty mutations. |
| A nested parameter refusal stays a refusal across two calls (1 (3 cases)) | covered | `execution_runs`: the three calls (`True`, `6`, `"Medium"`). |

## test_runtime_optional_reference_values.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Known nullable references resolve to null, never to their text (1 (5 cases)) | gap (closed) | Audit case (`test_runtime_optional_reference_values::...`, state `audit-empty-state`): `set` reads each of the test's five references (`_resolve_value`), replayed by `execution_handlers_vectors.rs`. |
| Unknown authored text stays literal (1 (4 cases)) | gap (closed) | Same audit case: the four texts. |
| The first scene arrives through a public parameter and keeps its integer revision (1) | covered | `execution_runs`: the call, with the bridge's state on entry; the record compares the stored scene (integer revision) and the mutations. |
| An omitted optional boolean stays typed (null, false, true) through a nested replay (1 (3 cases)) | covered | `execution_runs`: the three calls (no state bridge, the test's own combat dict). |
| An optional boolean still refuses text (1) | covered | `execution_runs`: `parameter_validation`. |

## test_runtime_parameter_defaults.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Nested calls apply missing defaults and keep explicit values (integer, boolean, string, array) (1 (4 cases)) | covered | `execution_runs`: the four top-level calls; the replay's nested executor runs the inner `leaf` calls and the result context holds both values. |
| Mutable defaults are fresh for each call and validated (1) | covered + n/a | `execution_runs`: the repeated call and the invalid default (`parameter_validation`). The test's append to a returned list is Python aliasing; Rust results are values. |
| Integer parameters refuse booleans before any effect, public and nested (1 (10 cases)) | covered | `execution_runs`: all ten calls; the record compares success, the error text and the (empty) mutations. |
| Unknown entity and participant ids are reported as unknown references (1) | covered | `execution_runs`: both calls; the record compares `unknown_references` and the failure kind. |
| The unknown-reference refusal is bounded and names only plain ids (1 (5 cases)) | covered + gap (closed) | `package_mechanic_vectors` "unknown references one / two / unsafe / four" (the owner-facing text, `package_mechanic.rs::unknown_reference_reason`); added "line break", "65 characters" and "64 characters" cases. |

## test_runtime_payload_cache.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The authority's runtime payload, tool and decision-scope caches (all) | reassigned | Tests `AuthorityOwner._runtime_payloads`, `_tools` and `_decision_scope_declaration`, the owner's caches: listed for reassignment to lane 3. |

## test_runtime_procedure_failures.py (6 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| An admitted procedure condition that fails only on evaluation (`1 % 0 == 0`) is a failure, not a success (1) | covered + gap (closed) | `execution_procedures_vectors` had `on_cond_error` (a parse failure) only. Added the test's procedure as a `procedure_audit` case, and its admission as a `ruleset_validation_vectors` case. |
| A `call` naming a tool that shares a procedure's name calls the tool, and its failure propagates (1) | gap (closed) | Added as a `procedure_audit` case (tool `inner` rejecting, procedure `inner` on another trigger), and the admission as a `ruleset_validation_vectors` case. |
| An explicit nested `trigger` failure is not the outer procedure's success (1) | covered + gap (closed) | `execution_procedures_vectors`: `on_outer` → `on_inner` with a failing `require`. Added the test's exact pair as a `procedure_audit` case. |
| A false procedure condition skips; a true one runs (1 (2 cases)) | covered + gap (closed) | `execution_procedures_vectors`: `on_flag`/`on_flag_off`, `on_hit_second` (conditions both ways). Added `1 == 0`/`1 == 1` as `procedure_audit` cases. The owner path: `package_mechanic_runs` (contexts from this file). |
| Through the owner: a failing condition or nested `call`/`trigger` leaves state, mutations and consequences unchanged, the revision advances by one, and a reopen sees the same (3 (4 cases)) | covered / lane 3 (owner) | The mechanic: `package_mechanic_runs` (contexts from this file). The owner's rollback, revision and reopen: asked of lane 3 (OWNER-L3-2). |

## test_runtime_state_objects.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A `from_state` object parameter replaces a caller-supplied value and is not exposed as a model argument (1) | covered | `package_mechanic_runs`: this file's mechanic context (a forged `geometry` parameter), replayed against Python's outcome. |
| An object parameter without `from_state` is refused at validation (1) | covered | `ruleset_validation_vectors`: the "requires from_state" refusal (`ruleset_validation_vectors.rs`). |
| A saved value of the wrong shape refuses before any effect runs (1) | covered | `package_mechanic_runs`: this file's context with `from_state` pointing at the geometry list; Python's "execution failed" refusal is the recorded outcome. |

## test_runtime_template_text.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A scalar list reads as values in text ("2, 17", "none" when empty), an unknown field stays as written, and a call's `{...}` parameter keeps the typed list (1 (4 cases)) | covered + gap (closed) | Text: `execution_vectors` logs `"none / a, b"` (an empty list and a list) and `{missing.x}` kept as written (`execution_vectors.rs`). The typed list through a call parameter was not checked: added an audit case (`audit: test_runtime_template_text::...`) whose helper stores the list it received, replayed by `execution_handlers_vectors.rs`. |

## test_saved_weapon_sets_migration.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The weapon-set migration chooses only a known loadout, never rewrites existing sets, and refuses with a pending action (7) | n/a | Tests `scripts/migrate_srd_lite_weapon_sets.py`, a one-off Python maintenance script the port does not replace or ship. |

## test_shot_effects.py (12 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Shot cues: area fire uses a visible zone without a target or impact; a hit keeps penetration and stop order and ends at the final contact; hidden sources, targets or contacts suppress the whole cue; misses pass beside the target, fade before walls, do not cross the target body, clip at visible bystanders but not the source body, and are suppressed when the muzzle starts inside geometry or the source overlaps the target (13) | gap (closed) | `direct_projection_runs` (new): every `project_shot_effect` call from these tests (16 kept), replayed against `sylvia_engine::exec::shot_effects` by `recorded_test_projections_match_python`. Before this, `package_mechanic_vectors` had the targeted `shot` cases only. |
| Malformed presentations are refused; the Ruleset style is copied without metadata or extra fields (12) | gap (closed) / n/a | `direct_projection_runs` (11 of the 12 malformed requests, and the style copy). The NaN origin is not kept: a recorded request is JSON. In the engine a non-finite origin fails `json_safe`, which `record_shot` catches as `PackageRuntimeError` and marks the presentation unavailable, the same outcome as Python's `None`. |

## test_spatial_area_volumes.py (11 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Sphere and cone membership: nearest occupied point and true circle, 3D height and gap, volumes past the map edge, forward bodies only, occupied slivers, tilted and vertical cones against an independent disk oracle, sorted and truncated membership without inactive bodies (11) | covered | `spatial_runs` (new): every `SpatialEngine.query` and admission call from these tests (300 kept), replayed by `every_recorded_spatial_call_answers_as_python` on Windows and Linux. |
| Invalid query shapes fail clearly (1 (11 cases)) | covered + n/a | `spatial_runs` (29 calls). The non-finite inputs (NaN or infinite values) cannot be kept as JSON: a handler audit case feeds an infinite and a NaN radius to `spatial_query` through an expression, as a package could; Python and Rust both refuse with "Finite number is required at $.shape.radius". |
| New query shapes are not admitted as persistent scene geometry (1 (2 cases)) | covered | `spatial_runs` (scene admission refusals). |
| The declarative runtime admits and runs area templates (1 (2 cases)) | covered | Admission: `direct_projection_runs` (`admission`); the run: `spatial_runs` (9) and `package_mechanic_runs`. |

## test_spatial_body_proximity.py (10 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Body proximity: crossing intervals for every admitted body pair, circle corners without the bounding square, vertical gaps and rounded corners in 3D, body height on vertical entry, endpoint contact versus an outside start, tangent contact, narrow and reversed segments (10) | covered | `spatial_runs` (48 calls from these tests). |
| A query reuses the snapshot and changes nothing (1) | covered / n/a | The answers: `spatial_runs`. No mutation: Rust's `SpatialEngine::query` takes `&self`. |
| Invalid physical queries fail clearly (1 (7 cases)) | covered + n/a | `spatial_runs` (19 calls). The non-finite inputs (NaN or infinite values) cannot be kept as JSON: a handler audit case feeds an infinite and a NaN radius to `spatial_query` through an expression, as a package could; Python and Rust both refuse with "Finite number is required at $.shape.radius". |
| Package admission accepts a closed query with context ids and refuses a negative radius (1) | gap (closed) | The test calls `_validate_spatial_query_effect` directly; added both documents to `ruleset_validation_vectors` (the second refused: "radius must be a finite valid radius or a template"). |

## test_spatial_circle_exposure.py (4 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Circle exposure samples follow the visible surface; the inside-footprint fallback stays finite; box samples keep the old grid; a thin blocker before the true circle surface is seen (9) | covered | `spatial_runs` (40 calls from these tests). |

## test_spatial_circle_overlap.py (7 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Circle overlap uses the declared diameter, not the physical box; tangent contact is clear; a source overlap can be left; short moves inside are overlap; vertical contact versus descent; fractional and reversed coordinates (6) | covered | `spatial_runs` (43 calls). |
| Invalid queries are refused (1 (5 cases)) | covered + n/a | `spatial_runs` (13 calls). The non-finite inputs (NaN or infinite values) cannot be kept as JSON: a handler audit case feeds an infinite and a NaN radius to `spatial_query` through an expression, as a package could; Python and Rust both refuse with "Finite number is required at $.shape.radius". |

## test_spatial_circle_routes.py (8 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Circle routes: a deterministic, clear, shorter detour; a direct allowed passage and a refused occupied endpoint; walls and the search bound kept; caller-priced directed edges; disjoint passages through polygon sampling; sixteen circles within the edge cap (7 (8 cases)) | covered | `spatial_runs` (398 calls). |
| Invalid route input and edge costs fail closed and stay bounded (2 (10 cases)) | covered + n/a | `spatial_runs` (28 calls). The non-finite inputs (NaN or infinite values) cannot be kept as JSON: a handler audit case feeds an infinite and a NaN radius to `spatial_query` through an expression, as a package could; Python and Rust both refuse with "Finite number is required at $.shape.radius". |

## test_spatial_clearance.py (7 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Clearance: an edge wall keeps both lanes and blocks crossing; a diagonal cannot escape a sealed corner; openings use the real body width, exact fits pass; circular clearance without the bounding square; an open hinged door keeps its obstruction and retraction clears it (6) | covered | `spatial_runs` (68 calls, the door's scene mutations included). |
| The public projection carries only visible geometry, placement and the height label; the material label is explicit bounded text (2) | covered | `spatial_runs` (scene admission) and `tactical_surface_runs` (`grid`, 3 calls). |

## test_spatial_engine.py (40 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Placement in a containing zone: the real body and 3D bounds, occupancy planes and exclusions, honest failures (8) | covered | `spatial_runs` (44 calls), replayed by `every_recorded_spatial_call_answers_as_python` on Windows and Linux. |
| Sweeps: the real footprint and every blocker in order, face and parallel tangency, vertical clearance and contracted bounds, the real origin and corner contact, stationary overlap, planes, defaults and exclusions, selected curves without box approximation (15) | covered | `spatial_runs` (74 calls). |
| Rays and supercover traversal: exact and versioned cells, stable corner ties, intervening entities and later surfaces, a ray starting inside a volume, and seeded bounded rays deterministic and JSON-safe (11) | covered | `spatial_runs` (530 calls, the 100 seeded rays and their reordered queries included). |
| A ray ending on a negative-axis corner completes (1 (2 cases)) | gap (closed) | The test runs the query in a child process, out of the recording's sight. New `audit_cases.rs::ray_ending_on_a_negative_axis_corner_completes` runs the test's scene and rays: Python's cells, no intersections, under two seconds. |
| Exposure: samples and occluders for partial visibility; height and observer angle (2) | covered | `spatial_runs` (15 calls). |
| Paths: metadata filters (ordinary paths, solid planes, the mover excluded, unadmitted filters refused), no diagonal corner cutting, weighted terrain and equal-cost ties, only the mover's footprint excluded, unknown movers refused (9) | covered | `spatial_runs` (98 calls). |
| A representative tactical path stays practical (1) | covered + gap (closed) | The answer: `spatial_runs`. The time bound: new `audit_cases.rs::representative_tactical_map_path_query_stays_practical`. |
| Zone and area queries return exact first entries and stable physical references (2) | covered | `spatial_runs` (8 calls). |
| Geometry revisions invalidate current queries while snapshots stay immutable; scene mutation changes one object, moves an entity with its whole footprint, refuses stale, missing, invalid, duplicate or cross-kind changes atomically (9) | covered / n/a | `spatial_runs` (32 calls: mutations, refusals and queries against old snapshots). Snapshot immutability itself: Rust snapshots are owned values. |
| Placement reference faces: the real rectangle and the point default, surface-nearest before origin-nearest, union clearance and origin ties, an inactive body and the real occupant, contracted map and zone, origin only after equal surface distance, unsupported and exhausted cases (17) | covered | `spatial_runs` (93 calls). |

## test_spatial_interface.py (7 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Scene admission captures a canonical immutable snapshot; query admission is closed and canonical; invalid scenes, cross-map, open or invalid queries are refused; result admission needs snapshot provenance and a closed shape (17) | covered + n/a | `spatial_runs` (28 calls: scene, query and result admission, refusals with code and path). One scene refusal is an infinite bound: The non-finite inputs (NaN or infinite values) cannot be kept as JSON: a handler audit case feeds an infinite and a NaN radius to `spatial_query` through an expression, as a package could; Python and Rust both refuse with "Finite number is required at $.shape.radius". |
| The shared contract has no Ruleset-specific vocabulary (1) | gap (closed) | New `audit_cases.rs::spatial_contract_contains_no_ruleset_specific_vocabulary` applies the same word list to `sylvia-engine/src/spatial`. |

## test_spatial_prism_volumes.py (11 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Prism membership follows the 3D direction; rectangular corners and closed faces; the horizontal prism against an independent rectangle-disk oracle; explicit up rotates the cross-section; direction and up magnitudes (subnormal included) do not change the area; a prism may extend past the map from an admitted origin; results keep revision, order and bounds (8) | covered | `spatial_runs` (360 calls). |
| Invalid or ambiguous prisms are refused; a prism is query-only, never scene geometry (2 (14 cases)) | covered + n/a | `spatial_runs` (36 calls). The non-finite inputs (NaN or infinite values) cannot be kept as JSON: a handler audit case feeds an infinite and a NaN radius to `spatial_query` through an expression, as a package could; Python and Rust both refuse with "Finite number is required at $.shape.radius". |
| A declared package query runs the prism with runtime templates (1) | covered | `spatial_runs` (5) and `package_mechanic_runs`. |

## test_spatial_runtime.py (21 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Admission accepts every closed spatial operation and refuses open, non-owned or invalid spatial effects and scene mutations (also nested in a procedure or a branch) and open or invented reference-face schemas (17) | gap (closed) | `direct_projection_runs` (`admission`): the 31 `validate_package_runtime` calls from these tests, with diagnostics. |
| Runtime spatial effects: sweeps record the real origin and keep query facts private; placement keeps the saved zone without new position authority; path evidence names the exact excluded mover; scene mutation advances live rays and keeps frozen evidence, and rolls back when a later effect fails; packages branch on ordered results and emit a digest, not the private result; a snapshot survives a scene change and a triggered sub-procedure; a missing scene or unregistered snapshot fails without mutation; reference faces use the saved surface (14) | covered | The mechanics: `package_mechanic_runs` (contexts from this file); their spatial calls: `spatial_runs` (60 kept). |
| An installed package's MCP commit reopens and replays identically (1) | covered / lane 3 (owner) | `spatial_runs` (17) and `package_mechanic_runs`; the reopen and replay: lane 3 (OWNER-L3-3's class). |
| Evidence: repeated reads share one entry, distinct reads hit the 128-entry limit, repeated snapshot references share evidence while changed scenes do not, explicit circle overlap reuses proven facts until a body changes, default origins and snapshot requests stay exact (5) | gap (closed) / n/a | New `spatial_bridge_sequences` vectors replay each test's steps on `MemoryStateBridge`: every answer, refusal ("Spatial query evidence exceeds the action limit", "Proximity entity is unavailable") and evidence count is Python's. A caller changing a returned answer is n/a: Rust answers are owned values. |

## test_spell_widget_projection.py (6 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Named spell checks are detached recorded equations; projection never recomputes totals or outcomes; invalid pool faces fall back without inventing a roll; recorded equations cannot reinterpret references; authored equation paths use the public boundary; featured equations are bounded and need actual numeric records (12) | gap (closed) | `direct_projection_runs` (new): every `project_result_card` and `validate_result_card_declaration` call from this file (19 kept), replayed by `recorded_test_projections_match_python`. |

## test_srd_action_result_cards.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A non-dice action has a current card with its committed effect (9) | covered | `package_mechanic_runs` (contexts from this file, outcomes and cards included); `spatial_runs` (4). |

## test_srd_casting_requirements.py (9 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The spell catalogue has complete source-derived casting headers; wrapped headers and material exceptions keep the real requirements; a missing component header fails generation (3) | n/a | Tests Python build tooling under `scripts/` that produces SRD Lite's runtime; the port reads the built runtime. |
| Casting components: an unavailable required component refuses without spending; verbal-only needs no gesture; an unknown component is not assumed available; combat and long casts default somatic availability without supplying it; a missing spell grant has an actionable refusal (7) | covered | `package_mechanic_runs`; `spatial_runs` (39). |

## test_srd_combat_result_cards.py (4 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Attack, Action Surge, Second Wind and resource cards keep the real damage, modifiers, granted action, healing roll versus recovery and capped change (9) | covered | `package_mechanic_runs` (outcomes with cards); `spatial_runs` (56). |

## test_srd_contingency_child_families.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Contingency child casting: the native eligibility and selection owners decide before any effect (the test runs the built effects on a prepared context) (all) | gap (closed) | `execution_runs`: the recorder now keeps a test's own `execute_effects` call on a context of parameters and variables, as a one-tool case (variables arrive through an `audit_vars` parameter); the calls from this file are kept and replay. |

## test_srd_contingency_concealment_children.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Contingency child casting: the native eligibility and selection owners decide before any effect (the test runs the built effects on a prepared context) (all) | gap (closed) | `execution_runs`: the recorder now keeps a test's own `execute_effects` call on a context of parameters and variables, as a one-tool case (variables arrive through an `audit_vars` parameter); the calls from this file are kept and replay. |

## test_srd_contingency_mask_children.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Contingency child casting: the native eligibility and selection owners decide before any effect (the test runs the built effects on a prepared context) (all) | gap (closed) | `execution_runs`: the recorder now keeps a test's own `execute_effects` call on a context of parameters and variables, as a one-tool case (variables arrive through an `audit_vars` parameter); the calls from this file are kept and replay. |

## test_srd_contingency_recovery_children.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Contingency child casting: the native eligibility and selection owners decide before any effect (the test runs the built effects on a prepared context) (all) | gap (closed) | `execution_runs`: the recorder now keeps a test's own `execute_effects` call on a context of parameters and variables, as a one-tool case (variables arrive through an `audit_vars` parameter); the calls from this file are kept and replay. |

## test_srd_creature_space_numeric_boundaries.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A rounded tangent passage qualifies and commits with 25 feet; signed-zero previews and commands use the same proofs (3) | covered + covered | `spatial_runs` (849), `player_action_check_runs` (9), `tactical_surface_runs` (24); the commits: `package_mechanic_runs`. |
| Equivalent numeric overlap identities keep the first proof; distinct non-zero coordinates keep distinct keys (6) | covered | `spatial_runs` (46), and the bridge's proof-key reuse in `spatial_bridge_sequences`. |
| Proof-key normalisation cannot admit invalid coordinates (1 (6 cases)) | covered + n/a | `spatial_runs` (33). The `nan`, `inf` and `-inf` coordinates are not JSON and are not kept; a non-finite query input is refused by both (handler audit case, "Finite number is required"). |

## test_srd_creature_space_route_continuation.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A detour panel and the engine command commit the same state; a detour reaction keeps the final destination and reopens before resuming (2) | covered + covered / lane 3 (owner) | `spatial_runs` (154), `player_action_check_runs` (5), `tactical_surface_runs` (15); the commits: `package_mechanic_runs`; the reopen: lane 3. |

## test_srd_creature_space_special_routes.py (4 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A paid mount uses the real initialised turn and keeps the rider's budget; a controlled steed carries its rider for free; fey teleport keeps its wall-crossing exception; a saved rider's teleport keeps both bodies and one bonus action (4) | covered | `execution_runs` (11 calls on the built tools) and `spatial_runs` (50). |

## test_srd_generation_boundaries.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Regeneration keeps authored rest tools and refuses a wrong placement (1) | n/a | Tests Python build tooling under `scripts/` that produces SRD Lite's runtime; the port reads the built runtime. |

## test_srd_initiative_cards.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The initiative card keeps every creature's roll and the order (2) | covered | `package_mechanic_runs`. |

## test_srd_lifecycle_result_cards.py (6 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A finished encounter carries no Dodge or old order; the encounter end clears short-lived budgets and keeps lasting effects; end turn shows each repeating save once and advance never rerolls; automatic encounter endings are meaningful; a pending opportunity card claims no attack or spent reaction (12) | covered | `package_mechanic_runs`; `spatial_runs` (75). |
| Every public operation declares a result or a routine activity (1) | n/a | Checks the bundled SRD Lite package data itself (runtime and package record), which the port reads unchanged. |

## test_srd_lite_allocated_target_facts.py (9 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Allocated targets qualify before staging; the last far recipient and the closed range boundary; plane and total cover are not caller facts; sight-required darts and unseen rays keep their rules; exploration keeps fictional facts without a scene; Magic Missile's primary target qualifies without a list; an empty ray allocation fails before payment; partial cover keeps recipient identity; nearby threat and reverse visibility use real creature facts (10) | covered | `execution_runs` (28 calls on the built tools) and `spatial_runs` (228). |

## test_srd_lite_area_save_caption.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Every selected spell has its authored display name (1) | n/a | Checks the bundled SRD Lite package data itself (runtime and package record), which the port reads unchanged. |

## test_srd_lite_attack_projection.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The scene projection of an attack stays ephemeral and keeps unrelated combat; quoted saved parameter keys survive (5) | n/a / covered | The test runs the bound effects with its own stub nested executor (it records the call and answers a canned result), which a replay cannot reproduce; the same owners run for real in the attack contexts of `package_mechanic_runs` (SRD Lite attack tests). The binding is `scripts/srd_lite_attacks.py` (Python tooling). |

## test_srd_lite_attacks.py (9 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Spell attacks: base and upcast cards, budget, retry and reopen; a miss spends once; natural twenties double dice; Scorching Ray's independent rays; a bad ray count refuses without spending; blinded melee disadvantage and capped reach; saved range and atomic refusal; Guiding Bolt's consumed advantage and two-turn expiry; Inflict Wounds' save, upcast and half damage (19) | covered | `package_mechanic_runs` (77 contexts from this file), `spatial_runs` (143). The reopen and retry: the owner (lane 3). |

## test_srd_lite_combat_scene_reentry.py (6 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Coordinate movement refuses exploration before scene reads or costs (1 (2 cases)) | n/a / covered | The test runs the movement roots with no nested executor, a configuration only tests can make (the package path always supplies one, and Rust has no such mode); the refusal itself is the package's, replayed in the SRD movement contexts of `package_mechanic_runs`. |
| Re-entry guidance, generated admission expressions and collections, hook order for the pending steed, Mage Hand placement and object admission before initiative (6) | n/a | Tests Python build tooling under `scripts/` that produces SRD Lite's runtime; the port reads the built runtime. |

## test_srd_lite_concentration_iteration.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The concentration cleanup branch keeps other casters' effects (4) | gap (closed) | `execution_runs`: the test's `execute_effects` calls, kept as one-tool cases (4). |

## test_srd_lite_coordinate_cones.py (8 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Retained vertical, horizontal and selected-apex cones with physical cover; circle targets and tilted axes on real bodies; the source apex against the disk, not its box; explicit origin inclusion and other planes; an invalid direction refuses without resource or random changes (20) | covered | `execution_runs` (33 calls on the built tools) and `spatial_runs` (242). |

## test_srd_lite_dispel_decision_widgets.py (4 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A selected light automatic receipt projects without a fake roll; a real higher-source check projects the real dice and the dynamic penalty (2) | covered | `execution_runs` (4 calls) and `direct_projection_runs` (the two cards, the context converted as the mechanic converts it). |
| Composing once, the raw-row drift guard, and new expressions within native limits (2) | n/a | Tests Python build tooling under `scripts/` that produces SRD Lite's runtime; the port reads the built runtime. |

## test_srd_lite_ending_renderer.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The production ending renderer keeps ordinary labels and hides unearned acts (1) | n/a | Runs the frontend's `app.js` under node; the frontend is unchanged by the port. |

## test_srd_lite_exploration_mage_hand.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The private object writer uses an admitted, bounded payload (1) | gap (closed) | `ruleset_validation_runs`: the test's `validate_ruleset_data` document, replayed by `recorded_test_documents_validate_as_python`. |

## test_srd_lite_expression_modes.py (6 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Call parameters resolve only template references, even inside quotes; an evaluated payload with effect-named keys is data and keeps literal prose (2) | gap (closed) | The test calls `resolve_params` and `_resolve_value` directly. A handler audit case runs both through effects (`set` of the payload, a `call` with the parameters): Python gives the test's expected values and Rust replays them. |
| The alias rewriter keeps human errors, expression roots and indexes, nested call and condition contracts, destinations and export sources (8) | n/a | Tests Python build tooling under `scripts/` that produces SRD Lite's runtime; the port reads the built runtime. |

## test_srd_lite_family_dispatch.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| All 117 selected paths, profiles, headers and paid owners kept; unknown facts never assumed false when omitting unselected families (6) | n/a | Tests Python build tooling under `scripts/` that produces SRD Lite's runtime; the port reads the built runtime. |

## test_srd_lite_fire_storm_circle.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A circle recipient uses the native intersection and origin policy and keeps real solid cover (6) | covered | `execution_runs` (6 calls) and `spatial_runs` (157). |

## test_srd_lite_fire_storm_geometry.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The cube intent passes normal parameter admission (1) | gap (closed) | Added the test's declaration (pooled, used by a tool) to `ruleset_validation_vectors`: valid, with its expansion digest. |
| Other spells' reaction transport is unchanged; Fire Storm or a generic cast still needs its origin transport (3) | n/a | Tests Python build tooling under `scripts/` that produces SRD Lite's runtime; the port reads the built runtime. |

## test_srd_lite_fire_storm_origin_placement.py (14 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Fire Storm origin placement: an unseen origin forms on the near side; seen or unspecified blocked origins refuse without payment; the first same-plane solid wins; passable, other-plane, floor-grazing and inactive geometry do not relocate; unadmitted shapes and casting from inside a solid refuse; relocated cubes stay contiguous; an unseen origin may start on the solid face; fractional faces and caster cover; rounding tolerance (19) | covered | `execution_runs` (19 calls on the built tools) and `spatial_runs` (474). |
| A staged unseen origin keeps its intent and the real receipt (1) | covered | `package_mechanic_runs` (4 contexts) and `spatial_runs` (40). The test's observer-wrapped `execute_tool` calls (4) are the mechanic's own and replay with it. |

## test_srd_lite_guardian_body.py (4 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Guardian bodies: true radius and height for circles, the original box distance kept, the real plane mismatch kept, no fabricated non-box body (14) | covered | `execution_runs` (14 calls) and `spatial_runs` (14). |

## test_srd_lite_healing.py (9 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Healing casts: real dice, budget, card, retry and reopen; the HP cap and dice header; self-healing by saved scene classification; blindness blocks Healing Word but not touch; SRD 5.2 healing without the old type exclusion; a dead target refuses without spending; a forged caller range cannot bypass the scene; a long rest replaces a real cleric spell; public NPC preparation uses its saved modifier and daily budget (16) | covered | `package_mechanic_runs` (41 contexts) and `spatial_runs` (32). Reopen and persistence: the owner (lane 3). |

## test_srd_lite_healing_widget_transport.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Committed healing totals form a valid card; the original d8 faces and totals survive the final cast transport (4) | covered + n/a | The parent capture: `execution_runs` (4, as one-tool cases); the cards: `direct_projection_runs` (4). The second step runs the restore and pool effects on a frame whose parameter names start with `_`, which a tool parameter cannot carry, so it is not kept (4 skips); those effects run for real in the healing contexts of `package_mechanic_runs`. |
| The healing capture keeps every original runtime owner (1) | n/a | Tests Python build tooling under `scripts/` that produces SRD Lite's runtime; the port reads the built runtime. |

## test_srd_lite_mage_alias.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The advertised Mage alias has a canonical saved source and a once-only cost; the real armour target refusal is atomic (3) | covered | `package_mechanic_runs` (17) and `spatial_runs` (16). |

## test_srd_lite_missile_iteration.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Composed darts reach each allocated target once (2) | n/a / covered | The test runs the bound effects with its own stub nested executor and roller, which a replay cannot reproduce. Magic Missile runs for real in `test_srd_lite_missiles.py`'s contexts in `package_mechanic_runs`. The binding is `scripts/srd_lite_missiles.py` (Python tooling). |

## test_srd_lite_missiles.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Split force darts roll each face and apply resistance per dart; later darts do not roll back a target the first killed; range and bad allocations are atomic; a saved Shield blocks each dart without extra spend; a wrong projectile count refuses atomically (6) | covered | `package_mechanic_runs` (17) and `spatial_runs` (24). |

## test_srd_lite_misty_step_exploration.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The pooled exploration destination fact uses supported native fields (1) | gap (closed) | Added the test's declaration (pooled, used by a tool) to `ruleset_validation_vectors`: valid, with its expansion digest. |
| The remaining tests check the Misty Step binding script (rest) | n/a | Tests Python build tooling under `scripts/` that produces SRD Lite's runtime; the port reads the built runtime. |

## test_srd_lite_mobility_support.py (7 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Longstrider: free exploration at level three with targets, cost, card and retry; the short-rest hour expires it before a wizard replacement; a paid cast refuses an invalid begin and completes once after reopen; self expiry inside an earned long rest; a fall death keeps the other recipient; exact dismissal; slot and distinct living recipients (7) | covered | `package_mechanic_runs` (35) and `spatial_runs` (104). Reopen and retry: the owner (lane 3). |

## test_srd_lite_offensive_lifecycle_incremental.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A dead frost owner skipped by real group initiative expires at a finite clock (1) | covered | `package_mechanic_runs` (15) and `spatial_runs` (20). |

## test_srd_lite_offensive_scaling_incremental.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Offensive scaling: two dice at level ten, SRD boundaries and high-level save admission, an imported multiclass total of twenty-four beams (3) | covered | `package_mechanic_runs` (35 contexts, cards included) and `spatial_runs` (35). |

## test_srd_lite_pending_area_preview.py (13 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A known pending area is public and inert and resolves no spell; terminal or cancelled windows remove only their overlay; hidden, absent, foreign, stale or exploration areas are not projected; cones and lines keep an inert envelope; an edge sphere is a labelled clipped extent; exact XY survives an empty vertical intersection; a direction change refreshes only owned geometry; zero XY intersection stays an honest absence; adjacent Fire Storm cubes keep exact boxes (27) | covered | `execution_runs` (38 calls on the built tools), `spatial_runs` (62) and `tactical_surface_runs` (`coordinate`, 60). |
| The capture copies the native qualified shape without private recipients; a failing native admission creates no preview (2 (5 cases)) | covered | `execution_runs` (5 `RulesetRuntime` calls) and `spatial_runs` (20). |
| Generated effects keep a bounded local DSL; forwarding keeps renamed and list exports (2) | n/a | Tests Python build tooling under `scripts/` that produces SRD Lite's runtime; the port reads the built runtime. |

## test_srd_lite_persistent_refresh_binding.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The explicit state owner refreshes the bound saved state; the parameterless wrapper uses its exact receiver and refuses unsafe drift (5) | n/a | Tests Python build tooling under `scripts/` that produces SRD Lite's runtime; the port reads the built runtime. |

## test_srd_lite_persistent_spell_map.py (11 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Persistent spell bodies: known bodies get public feedback without changing mechanics; unknown bodies stay private; mismatched identities refuse before presentation; a stone panel needs its real source serial; Mage Hand uses the force marker and never shows an eye; inactive bodies are removed; range extents are labelled honestly; the anchor gate omits distant or private bodies; anchor results reset; a static light does not inherit the held light's anchor (16) | covered | `execution_runs` (18 calls), `spatial_runs` (5) and `tactical_surface_runs` (`coordinate`, 10). |
| New effects obey the DSL's expression, literal and for-each limits (1) | n/a | Tests Python build tooling under `scripts/` that produces SRD Lite's runtime; the port reads the built runtime. |

## test_srd_lite_point_area_bodies.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Spheres use the real circle and vertical body; circle caster range uses the true body and zero radial distance; cover excludes the caster only when the origin is inside its true circle (12) | covered | `execution_runs` (16 calls) and `spatial_runs` (175). |

## test_srd_lite_point_area_cover.py (4 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The least-blocked cube origin controls each recipient; duplicate facts refuse before payment or dice; source-only cover and other-plane facts keep existing behaviour; a malformed origin fact refuses without change (7) | covered | `execution_runs` (7 calls) and `spatial_runs` (230). |

## test_srd_lite_reaction_grants.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A prepared creature gets the base opportunity reaction; a prepared guard's real reaction and saved movement (3) | covered | `package_mechanic_runs` (22), `player_action_check_runs` (18), `spatial_runs` (99), `tactical_surface_runs` (40). |
| The grant generator is idempotent and keeps every consumer and explicit restrictions; reaction decisions are idempotent (4) | n/a | Tests Python build tooling under `scripts/` that produces SRD Lite's runtime; the port reads the built runtime. |

## test_srd_lite_runtime_expression_text.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| No call parameter in SRD Lite reaches its tool as literal brace text; the check recognises the shapes it guards; the dwelling identity guard sees the wall identities the dwelling creates (3) | n/a / covered | Scans of the bundled runtime with the test's own helper; the port reads that runtime unchanged, and how Rust resolves those parameters is replayed wherever they run (`package_mechanic_runs`). |

## test_srd_lite_sleet_ground.py (18 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Sleet ground under shadows: clear ground; an unrelated column changes nothing; column shadows split an exposed route; walls from the ground block behind them; routes before the column; box-corner rays blocked; inactive, other-plane or non-blocking geometry casts no shadow; adjacent faces; ground gaps; overlapping shadows once; top-origin box shadows; grazing a solid top; elevated ground at route height; a platform origin cannot see through it; air is not difficult ground; an origin inside a solid refuses; the retained terrain owner remaps the clipped crossing and exports only exposed ground (21) | covered | `execution_runs` (21 calls on the built tools) and `spatial_runs`. |

## test_srd_lite_staged_widget_handoff.py (4 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A saved slow roll restores null or the original dice without the random stream; the completed card features the real save without changing damage or receipts; the equation preview keeps its four-row bound (6) | gap (closed) | `execution_runs`: the tests' `execute_effects` calls as one-tool cases (6), and the card in `direct_projection_runs` (context converted as the mechanic converts it). The binding is Python tooling. |

## test_srd_lite_sunburst_origin.py (11 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Sunburst origin: strict interior versus boundary contact; grazing a floor top; crossing a solid interior refuses; non-blocking geometry ignored; ending on the near face; an unseen sunburst uses the formed sphere, the first same-plane wall or the requested point; no forming inside a solid; an unseen origin on the face (19) | covered | `execution_runs` (19 calls) and `spatial_runs` (68). |
| A staged unseen Sunburst uses the real sphere and receipt (1) | covered | `package_mechanic_runs` (4) and `spatial_runs` (35); the observer-wrapped calls are the mechanic's own. |

## test_srd_lite_thaumaturgy_exploration.py (7 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Thaumaturgy in exploration: fire-source feedback, cap, retirement and expiry; remote facts and printed operations fail before payment; fire needs a real burning flame and facts cannot be replaced; locks refuse before payment; a door consequence reconciles at the new combat position (19) | covered | `execution_runs` (60 calls on the built tools) and `spatial_runs`. |
| Combat, other cantrips and public contracts kept; new expressions and loops fit the runtime (2) | n/a | Tests Python build tooling under `scripts/` that produces SRD Lite's runtime; the port reads the built runtime. |

## test_srd_lite_vertical_cones.py (8 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Vertical cones: membership by the real box body, horizontal directions kept, the vertical apex in the source, invalid intent refuses before mutation, tilted directions, scenery is not a breath target, overhead blockers give cover, an obstruction without cover facts fails cleanly (21) | covered | `execution_runs` (23 calls) and `spatial_runs` (102). |

## test_srd_lite_ward_body.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Ward bodies: the current boundary includes contact without centre or square proxies; diagonals use the round footprint; height combines with the horizontal gap; relation, plane and suppression still qualify first; a following query uses changed positions (13) | covered | `execution_runs` (20 calls) and `spatial_runs` (71). |

## test_srd_lite_web_ring_fire.py (4 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A ring of fire burns only web cells with real positive contact; translated rings; other-plane or stale fire does not burn; straight-wall contact kept (11) | covered | `execution_runs` (22 calls). |

## test_srd_overlay_ice_storm.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Ice Storm with display overlays: a real area hit skips the inert overlay before the plane requirement; unmarked, false and misspelled markers keep the requirement; ground qualification and plane stay authoritative; markers on bodies or geometry do not bypass it; a shared cylinder without retained ground selects entities only (11) | covered | `execution_runs` (12 `RulesetRuntime` calls) and `spatial_runs` (49). |

## test_srd_recovery_result_cards.py (6 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Recovery cards: a natural-twenty death save keeps the turn; an unrecovered save runs end-turn effects; death-save, stabilisation, grapple-escape and opportunity cards keep the real rolls, DCs, damage and reaction (13) | covered | `package_mechanic_runs` (20 contexts, cards included) and `spatial_runs`. |

## test_srd_spell_result_cards.py (7 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Spell cards: 64 area saves and damage within the operation budget; spell families record each target and the resource change; attack cards match damage and adjusted rolls; multi-target cards keep distinct outcomes; large attack and area casts keep every result; healing cards keep capped gains; Bane distinguishes foregone and successful saves (15) | covered | `package_mechanic_runs` (37 contexts, cards included) and `spatial_runs` (195). |

## test_sunburst_repeat_followup.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A successful Sunburst repeat save removes its own blindness source, with one end-turn save per turn and the cards naming it (1) | covered | `package_mechanic_runs`: the cast and every end-turn context from this test, outcomes and cards included. |

## test_srd_attack_spell_consequences.py (13 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Attack-spell consequences: speed reduction until the caster's next start; Dodge loses its benefit at zero speed; next-attack advantage consumed even when cancelled or missed; delayed damage once at the target's next end with upcast dice and the card's final conditions; unused effects expire at the caster's next end; another spell attack consumes the saved benefit; misses install nothing; advantage only on the first roll; speed sources do not stack and Dash uses the reduced speed; healing blocks survive later casting; healing sources share the prohibition (17) | covered | `package_mechanic_runs` (107 contexts) and `spatial_runs` (259). |
| A delayed effect survives reopen and a free-time retry cannot repeat damage (1) | covered / lane 3 (owner) | `package_mechanic_runs` (2). Reopen, retry and persistence: the owner (lane 3). |

## test_srd_lite_areas.py (10 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Lite areas: roll, save, damage, scene membership, budget and reopen; closed sphere boundaries; forged origins refuse atomically; closed cone bases and authoritative direction; no cone apex outside the caster; staged areas keep their origin through reopen and completion; invalid staged origins refuse before reservation; areas ignite unheld objects once; area charmers cannot be omitted by a forged list; forged unrelated recipients stay unharmed (17) | covered | `package_mechanic_runs` (71 contexts) and `spatial_runs` (381). Reopen, retry and persistence: the owner (lane 3). |

## test_srd_lite_attack_geometry.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A real nearby enemy gives ranged disadvantage despite forged intent; condition criticals use real distance and persist; a real ray miss, critical and later defeated target (5) | covered | `package_mechanic_runs` (15) and `spatial_runs` (44). |

## test_srd_lite_false_life.py (5 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| False Life: the rolled pool scales with its slot and retries persist; an existing pool does not stack and the saved choice decides; preparation changes keep the temporary hit points; a long rest clears it; a real creature attack consumes the pool first (7) | covered | `package_mechanic_runs` (27 contexts, the choice included) and `spatial_runs`. Reopen, retry and persistence: the owner (lane 3). |

## test_srd_lite_multicaster_persistence.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| An independent caster survives another source's end, then expires and reopens (2) | covered / lane 3 (owner) | `package_mechanic_runs` (8). Reopen, retry and persistence: the owner (lane 3). |

## test_srd_advancement_result_cards.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The short-rest card uses the selected die and the capped recovery; award and level-choice cards report only committed gains (8) | covered | `package_mechanic_runs` (29 contexts, cards included). |

## test_party_action_control.py (8 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Player controls and party scope: a failed player action reopens with its origin and without re-execution, and refuses gameplay or an invalid origin; single-character control refuses a visible companion and stays available outside an encounter; map and fixed party actions recheck the same actor scope; whole-squad control and the GM handoff update the party and old cards; controls follow the open turn; entity-only controls keep party membership and scope fences (15) | covered (checks) + lane 3 (owner) | Lane 2's part, the player checks and previews and their surfaces: `player_action_check_runs` (16 calls from this file), `tactical_surface_runs`, `spatial_runs`; the mechanics: `package_mechanic_runs`. The control scope, origins, reopen, turn and handoff are the owner's: lane 3 (OWNER-L3-8). |

## test_player_actions.py (12 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A player action's origin, result and exact retry survive reopen; active GM work refuses a click without queueing; a direct action refuses new GM work until mechanics finish; a player choice keeps its origin through restart and resolution; player results reach the GM as application data; confirmation binds the exact selection and saves the response policy, and does not authorise a new revision; an invalid policy disables direct controls but keeps chat mechanics; a response failure, reopen and retry keep one saved action; the response transport validates the saved action first (10) | covered (checks) + lane 3 (owner) | Lane 2's part: `player_action_check_runs` (14 calls from this file), `tactical_surface_runs`, `spatial_runs`, `package_mechanic_runs`. Origins, fencing, queueing, reopen and transport: lane 3 (OWNER-L3-8). |
| A Ruleset cannot forge the player-control origin (1) | lane 3 (owner) | Lane 3 (OWNER-L3-8). |
| The frontend's player-action, card-action and party-panel tests pass under node (1) | n/a | The frontend's JavaScript tests, unchanged by the port. |

## test_tactical_grid_ui.py (13 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The manifest admits the built-in tactical grid, closed selection bindings and declared spatial capabilities; it refuses unknown features and unbounded selection sources (5) | lane 1 | `manifest_from_record` is lane 1's port (LANE1-4: closed by lane 1 in 7f41d0df (`manifest_vectors` and `package_library_vectors` projected surfaces; lane 1's part 3 PR)). |
| Projection omits hidden objects and private metadata, is deterministic and bounded; dynamic intents bind only declared selections at the current map revision; prepared zones, device bindings and owner paths bind as declared; stale or undeclared renderer input is refused (8) | covered | `tactical_surface_runs` (new; 18 `grid`/`tactical` calls from these tests) and `spatial_runs` (the scenes), replayed by `recorded_test_calls_match_python` and `every_recorded_spatial_call_answers_as_python`. |
| An installed tactical surface commits, refreshes, reopens and refuses stale input; an invalid saved scene reaches the frontend as a public unavailable panel; an optional unauthored scene stays absent (4) | covered + lane 3 (owner) | The projections and the player check: `tactical_surface_runs`, `player_action_check_runs`; the mechanic: `package_mechanic_runs`. The panel, reopen and stale refusal: lane 3 (OWNER-L3-7). |

## test_surface_keyed_values.py (6 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Keyed values keep zero and negative values and omit missing data (1) | covered + gap (closed) | `surface_source_vectors` (324 `keyed_values` cases, missing keys and values included, none with zero or negative numbers); added the test's own source and values (`{"a": 0, "b": -2}`). |
| The manifest admits keyed values as a nested surface query and refuses malformed, unbounded or too-deep ones (7) | lane 1 | `manifest_from_record` and `project_surfaces` are lane 1's ports (LANE1-4: closed by lane 1 in 7f41d0df (`manifest_vectors` and `package_library_vectors` projected surfaces; lane 1's part 3 PR)). |
| The owner omits a surface whose keyed values nest a private source; an empty Ruleset owner projects no game values (3) | lane 3 (owner) | Lane 3 (OWNER-L3-7). |

## test_public_zone_display_anchor.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| A display anchor uses the current visible active entity without exporting the reference; an extent fails closed for an anchor the entity contract hides; a static extent keeps the public contract (12) | covered | `tactical_surface_runs` (`coordinate`, 24 calls) and `spatial_runs` (12). |

## test_public_zone_display_geometry.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Public display admits only a shape and runs no query; invalid geometry fails closed without private metadata; unknown zones and other objects never become public (11) | covered + n/a | `tactical_surface_runs` (`coordinate`, 20 calls) and `spatial_runs` (18). One case has a NaN radius, which saved scene JSON cannot hold (the projection reads saved state), so it is not kept. |

## test_piece_table.py (6 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Each viewer gets only their own pieces and the public table; a concealed replacement leaks no ids, labels or actions; tile presentation stays hidden and bounded; an invalid public table fails without reflecting source data (10) | covered | `tactical_surface_runs` (`piece_table`, 17 calls). |
| The viewing identity is stable during other actors' turns (1) | covered | `decision_scope_vectors` (`player_viewer_ids` for every case, with and without a declaration). |
| A declared table reaches the ordinary owner and reopens without hidden pieces (1 (4 cases)) | covered + lane 3 (owner) | `tactical_surface_runs` (16) and `player_action_check_runs` (4); the reopen: lane 3 (OWNER-L3-7). |

## test_result_cards.py (13 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Activity labels are bounded public values that cannot read live or private state (1) | gap (closed) | `direct_projection_runs` (new): every label projection and `validate_activity_label` call these tests make, replayed by `recorded_test_projections_match_python`. |
| Card projection: declared footprint and zero-detail filter, recorded equations (numbers, die size, detached), bounded result rows that cannot resolve new references, no empty card, large composed detail rows within a bound, Ruleset-controlled fields and historical button arguments, invalid or non-public values falling back (18) | gap (closed) | `direct_projection_runs`: each `project_result_card` and `validate_result_card_declaration` call from these tests (57 kept). One `nan` case is not kept: a Rust JSON value cannot hold NaN, and a saved card is JSON (`differences.md` row 3's class). |
| An invalid authored card reports its field before package publication (1) | covered + lane 3 (owner) | `package_runtime_vectors`: a result card whose `summary[0].value.path` is outside `parameters`/`context` is refused at `$.tools.<tool>.metadata.result_card.summary[0].value.path` ("Card paths begin with parameters or context."). The install refusal and the empty candidate list: lane 3 (OWNER-L3-6). |
| A card is saved with its action; an invalid presentation does not undo it; the saved card and label survive a reopen and a replay (1 (3 cases)) | covered / lane 3 (owner) | The mechanic's outcome, card and label included: `package_mechanic_runs`. The `TOOL_CARD` projection after reopen and the replayed result: lane 3 (OWNER-L3-6). |
| The shared renderer shows saved fields, and only the operation status for an invalid card (1) | covered / n/a | The card: `direct_projection_runs`. The renderer is the frontend's JavaScript (run under node), unchanged by the port. |
| Bundled d20 cards present recorded success, failure and no roll (1 (2 cases)) | covered | `package_mechanic_runs`: SRD Lite `d20_test` and `unbound_d20_test` contexts from this test. |

## test_runtime_content_definitions.py (6 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The runtime definition covers the neutral fixture and SRD Lite, both admitted (1) | covered | `package_runtime_vectors` `shipped` (SRD Lite and the fixture with their package records' declarations), and `direct_projection_runs` (new) replays the test's own two admissions. The `PACKAGE_RUNTIME_SCHEMA` check is lane 1's content schema (`content_vectors`). |
| The schema-subset definition matches admission and refuses an unknown keyword and an invalid description (1) | lane 1 | `validate_json_schema` is lane 1's schema admission (LANE1-3: closed by lane 1 in bd0ff263 (`schema_admission_vectors`, the subset example and invalid descriptions; lane 1's part 3 PR)). |
| Unknown root and parameter fields, duplicate YAML fields and ignored tool fields (`preconditions`, `result`, `range.unit`) are refused with their paths (5) | gap (closed) | `direct_projection_runs` (`admission`): each `validate_package_runtime` call these tests make (7 kept), with diagnostics, replayed by `recorded_test_projections_match_python`. |
| Authored range and procedure details survive runtime loading (1) | gap (closed) | `package_runtime_vectors` `tables` record only the refused tool names. New `audit_cases.rs::authored_range_and_procedure_details_survive_runtime_loading` loads the test's runtime and checks the tool's `range` and the procedure's `description` and `narrative`. The content shape: lane 1. |

## test_bundled_caster_spell_materials.py (2 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The case list covers every bundled caster and material spell (1) | n/a | A check of the test's own case table against the bundled SRD Lite data, which the port reads unchanged. |
| A prepared material spell is not refused for missing supplies; the expected refusals hold (all cases) | covered | `package_mechanic_runs` (casting contexts from this file) and `spatial_runs` (85 calls). |

## test_action_sequences.py (32 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The native control fixture uses the current bundled Lite declarations (1) | n/a | A check of the test fixture against the bundled package record, which the port reads unchanged. |
| Trigger Discipline sequences: multi-actor order and future stance are preview only; a visible enemy, an ineligible device or an unknown actor is refused; queue version and confirmation bind the exact order; resource depletion keeps the prefix and the unspent suffix; confirmation and the explicit team boundary (7) | covered + gap (closed) | `action_sequence_runs` now keeps the runs from the cleaned TD fixture (`tests/fixtures/td-native-panels-0.1.6`), which the first recording left out as private (286 runs in all, up from 177); the checks, previews and mechanics: `player_action_check_runs`, `spatial_runs`, `package_mechanic_runs`. |
| Queue reading and editing change no native mechanics; intentions cannot replace declared mechanics or duplicate ids; sequence identity is session-owned; concurrent duplicate submissions cannot spend twice; an external change stops a stale queue; agent ownership refuses execution while busy; public commands refuse bypass flags; uncertain post-commit replies recover the native receipt, and a foreign change after one is stale on read and reopen (11) | covered | `action_sequence_runs` (`read`, `compose`, `execute`, `last_attempt_commit`, each with its owner trace), replayed by `action_sequence_runs.rs`. |
| Native Lite sequences: move-cast-move rechecks map revisions; a spent action stops a second cast; a displayed NPC cannot be queued; a companion role grants no control; a declared choice pauses and reopens; melee reach is recomputed after movement; the next destination uses real geometry; a saved reaction boundary stops old intentions; leaving reach pauses at the native reaction; opportunity decisions are durable; ineligible guards do not interrupt; tied reactors do not repeat movement or cost; a full-size body on the reach edge pauses without a zero-move cost; fractional reach prefixes and remainders are charged; sub-minimum and full excess cannot charge a fractional prefix; a staged NPC concentration receipt is saved once (25) | covered | `action_sequence_runs`, with every check, preview, spatial call and mechanic context these tests reached: `player_action_check_runs`, `spatial_runs`, `tactical_surface_runs`, `package_mechanic_runs`. Reopen and durability: the owner (lane 3). |
| Sequence states have one plain string writer and production enforces no move table (1) | n/a | Inspects the Python module's source structure. The transitions themselves are compared by `action_sequence_runs`. |

## test_shipped_lite_choice_compatibility.py (6 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Compatible and adapted tier-one choices materialize without substitution (2 (4 cases)) | lane 1 | `resolve_campaign_library_selection`, `materialize_library_party` and `save_reusable_participant` are lane 1's ports (LANE1-5: closed by lane 1 in 8e58acc3 (`audit_party_runs`; lane 1's part 3 PR)). |
| Grant validation: chthonic level-three grants stay complete with False Life; ancestry acquisition and early-spell refusals; adapted levelled spells keep their charge identity and limit (11) | covered | `validate_srd_spell_grants` through the package mechanic: `package_mechanic_runs` (contexts from this file). |
| The infernal adaptation keeps a spent charge across a save (1) | covered / lane 3 (owner) | `package_mechanic_runs`; the saved snapshot: lane 3's class (OWNER-L3-3). |

## test_starting_advancement.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Level-one cards queue the plan start for the player and a companion without changing anything (1) | lane 1 | Library selection and party materialization are lane 1's ports (LANE1-5: closed by lane 1 in 8e58acc3 (`audit_party_runs`; lane 1's part 3 PR)). |

## test_starting_advancement_flow.py (3 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| The initial queue is durable and ordered and changes no card or starting resource (1 (4 cases)) | lane 1 + lane 3 (owner) | Lane 1 (LANE1-5: closed by lane 1 in 8e58acc3 (`audit_party_runs`; lane 1's part 3 PR)) for the materialized party and queue; lane 3 for durability. |
| Normal choices, cancel, reopen and replay never duplicate initial levels or awards; the starting choice has one durable automatic response origin (2) | covered / lane 3 (owner) | The advancement mechanics and choice resolutions: `package_mechanic_runs`. Cancel, reopen, replay and the response origin: lane 3 (OWNER-L3-8's class). |

## test_fc07_supply_reconciliation.py (1 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| An expedition inventory and quantity update keeps an untracked inactive weapon set, hit points, resources and combat as they were (1 (2 cases)) | covered | `package_mechanic_runs`: the `update_srd_carried_inventory` contexts (3 per case), from the supplementary recording of the files added on 1 Dec. |

## test_integrated_worker_seams.py (7 tests)

| Group (tests) | Class | Evidence |
| --- | --- | --- |
| Dragon's Breath expiry clears its concentration; mass healing names its receivers and saved targets; environment sight composes with a ray attack; Ice Storm's cylinder selects the creatures inside; Guardian entry damage does not repeat on exit or re-entry; Sunburst's sphere has valid recipient arrays; the area damage card shows the concentration roll (7) | covered | `package_mechanic_runs` and `spatial_runs`: every cast, turn and lasting-time context from these tests, outcomes and cards included, from the supplementary recording (22 mechanic contexts, 138 spatial calls). |
