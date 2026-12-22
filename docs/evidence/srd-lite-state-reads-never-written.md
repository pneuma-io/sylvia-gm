# SRD Lite: state the tools read and nothing writes

The state declarations (`state_kinds` in `rulesets/srd-lite/runtime/ruleset.yaml`) list every field SRD Lite's tools keep. 227 of those fields, in 81 groups, are read by some tool and written by none. This table names, for each group, the spell whose tools read it and whether that spell is in SRD Lite's catalogue (`definitions.spells`).

- **Fault**: a spell in the catalogue, or ordinary play, reaches the read. A player can meet it.
- **Dead upkeep**: only spells outside the catalogue reach the read. The full spell suite is kept for after launch; until then this upkeep can go, and its history names it.
- **Dead read**: a read left behind with nothing to read.

The groups are the "Read, never written" lists of `cargo xtask ruleset draft-state`. A field written whole, from a variable or as an object, counts as writing every field inside it, even where another tool sets it to null. A write to an element the tool picks as it runs counts for any named one. So a field inside a group some tool writes whole is not listed, though the draft doesn't see which fields that write holds.

Three steps work out a field's name as they run: True Polymorph's restore (`target_state.{_tp_restore_field}`), Time Stop's budget (`{_srd_budget_field}`, of the fight record and of the caster) and `remove_srd_condition` (`timed_condition_unowned_{condition}`). None is a field of its own, so the declarations name none, and none counts here as writing any one field.

"Findings" is how many `state_field_never_written` findings the ruleset check gives the group. The check goes by the declarations, so it says nothing about the fields inside a group declared open (`{}`). Where the only writes to such a group set it to null, or write one field inside it, the group itself counts as written and gives none.

| Kind | Group | Fields | Spell | In catalogue | Verdict | Findings | Notes |
|---|---|---|---|---|---|---|---|
| combat | `pending_action` | 1 | ordinary play |  | fault | 1 | no spell: the shared action flow reads it (107 tools), nothing sets it |
| creature | `bard_level` | 1 | ordinary play |  | fault | 1 | no spell: rest recovery reads a class level nothing sets |
| creature | `constitution_score` | 1 | ordinary play |  | fault | 1 | no spell: Respiration reads it; creatures keep ability_scores.constitution |
| creature | `equipment` | 1 | Finger of Death (`finger_of_death`) | yes | fault | 1 | Finger of Death's zombie scene reads the corpse's equipment, which state never holds (also Animate Dead and Create Undead bodies) |
| creature | `equipment_abilities` | 2 | ordinary play |  | fault | 2 | no spell: Respiration reads it |
| creature | `exhaustion_recovery_blocked` | 1 | ordinary play |  | fault | 1 | no spell: finishing a rest reads it |
| creature | `finger_verbal_order` | 2 | Finger of Death (`finger_of_death`) | yes | fault | 0 |  |
| creature | `reincarnate_native_traits` | 4 | ordinary play |  | fault | 4 | no spell: `set_srd_rest_activity` offers trance, which needs the traits Reincarnate would install, so it always refuses |
| creature | `species` | 1 | ordinary play |  | fault | 1 | no spell: the space rule reads it (halfling); a character's species is in the sheet, never in state |
| state | `freezing_sphere_ice` | 4 | Freezing Sphere (`freezing_sphere`) | yes | fault | 0 |  |
| state | `thunderwave_current_cast` | 7 | Thunderwave (`thunderwave`) | yes | fault | 6 |  |
| state | `thunderwave_pending_motion` | 11 | Thunderwave (`thunderwave`) | yes | fault | 11 |  |
| anchor | `size` | 1 | Antipathy/Sympathy (`antipathy_sympathy`) | no | dead upkeep | 1 | read only by the Antipathy/Sympathy anchor |
| combat | `simulacrum_turn_source_id` | 1 | Simulacrum (`simulacrum`) | no | dead upkeep | 1 |  |
| creature | `animated_attack_bonus` | 1 | Animate Objects (`animate_objects`) | no | dead upkeep | 1 | the Slam check applies only when created_spell_id is animate_objects |
| creature | `animated_command_turn` | 1 | Animate Objects (`animate_objects`) | no | dead upkeep | 1 |  |
| creature | `animated_object_source_id` | 1 | Animate Objects (`animate_objects`) | no | dead upkeep | 1 |  |
| creature | `animated_order` | 1 | Animate Dead (`animate_dead`) | no | dead upkeep | 0 | also Create Undead; `animated_turn_order` is copied from it, so it goes with it |
| creature | `animated_slam_expression` | 1 | Animate Objects (`animate_objects`) | no | dead upkeep | 1 |  |
| creature | `animated_slam_modifier` | 1 | Animate Objects (`animate_objects`) | no | dead upkeep | 1 |  |
| creature | `barrier_source_id` | 1 | Wall of Force (`wall_of_force`) | no | dead upkeep | 1 |  |
| creature | `body_interred` | 1 | Hallow (`hallow`) | no | dead upkeep | 1 |  |
| creature | `carried_by` | 1 | True Polymorph (`true_polymorph`) | no | dead upkeep | 1 |  |
| creature | `concentration_active` | 1 | Clone (`clone`) | no | dead upkeep | 1 | read only when a Clone's original dies |
| creature | `created_insect_attacks_per_action` | 1 | Giant Insect (`giant_insect`) | no | dead upkeep | 1 |  |
| creature | `created_insect_form` | 1 | Giant Insect (`giant_insect`) | no | dead upkeep | 1 |  |
| creature | `creature_kind_tags` | 1 | Antipathy/Sympathy (`antipathy_sympathy`) | no | dead upkeep | 1 |  |
| creature | `data` | 2 | Conjure Fey (`conjure_fey`) | no | dead upkeep | 2 |  |
| creature | `feast_consumption_tick` | 1 | Heroes’ Feast (`heroes_feast`) | no | dead upkeep | 1 |  |
| creature | `fly_speed` | 1 | Animal Messenger (`animal_messenger`) | no | dead upkeep | 1 | read only by Animal Messenger; the name is also wrong (creatures keep flying_speed) |
| creature | `form_equipment_mode` | 1 | Warding Bond (`warding_bond`) | no | dead upkeep | 1 | read only by the Warding Bond ring check |
| creature | `form_id` | 1 | Disguise Self (`disguise_self`) | no | dead upkeep | 1 |  |
| creature | `has_timed_senses` | 1 | Simulacrum (`simulacrum`) | no | dead upkeep | 1 |  |
| creature | `intrinsic_magic_weapon_ids` | 1 | Magic Weapon (`magic_weapon`) | no | dead upkeep | 1 | read only in the Magic Weapon branch |
| creature | `known_circle_sigils` | 1 | Teleportation Circle (`teleportation_circle`) | no | dead upkeep | 1 |  |
| creature | `known_travel_plants` | 1 | Transport via Plants (`transport_via_plants`) | no | dead upkeep | 1 |  |
| creature | `logical_actor_id` | 1 | Magic Jar (`magic_jar`) | no | dead upkeep | 1 |  |
| creature | `magic_jar_physical_scores` | 1 | Magic Jar (`magic_jar`) | no | dead upkeep | 0 |  |
| creature | `metadata` | 1 | Detect Magic (`detect_magic`) | no | dead upkeep | 1 | read only by the information-spell scan (Detect Magic, Locate Object, Clairvoyance, Commune with Nature and others), none in the catalogue |
| creature | `pending_secure_area_speech` | 1 | Forbiddance (`forbiddance`) | no | dead upkeep | 1 |  |
| creature | `plane_shift_linked_hands` | 2 | Plane Shift (`plane_shift`) | no | dead upkeep | 1 |  |
| creature | `retained_attack_source_id` | 1 |  |  | dead upkeep | 1 | no spell in the catalogue starts a retained spell attack: nothing sets that concentration family |
| creature | `see_ethereal` | 1 | See Invisibility (`see_invisibility`) | no | dead upkeep | 1 | also True Seeing |
| creature | `see_invisible` | 1 | See Invisibility (`see_invisibility`) | no | dead upkeep | 1 |  |
| creature | `selected_clone_body_source_id` | 1 | Clone (`clone`) | no | dead upkeep | 1 |  |
| creature | `sending_blocks` | 2 | Sending (`sending`) | no | dead upkeep | 1 |  |
| creature | `simulacrum_character_data` | 1 | Simulacrum (`simulacrum`) | no | dead upkeep | 1 |  |
| creature | `simulacrum_character_original` | 1 | Simulacrum (`simulacrum`) | no | dead upkeep | 1 |  |
| creature | `simulacrum_character_source_sha256` | 1 | Simulacrum (`simulacrum`) | no | dead upkeep | 1 |  |
| creature | `simulacrum_repair` | 2 | Simulacrum (`simulacrum`) | no | dead upkeep | 0 |  |
| creature | `species_lineage` | 1 | Clone (`clone`) | no | dead upkeep | 1 | also Reincarnate |
| creature | `srd_object_patterns` | 9 | Creation (`creation`) | no | dead upkeep | 1 | read only in the Creation branch of the object tool it shares with Mending |
| creature | `tsunami_swim_receipt` | 11 | Tsunami (`tsunami`) | no | dead upkeep | 11 |  |
| creature | `water_breathing` | 1 | Water Breathing (`water_breathing`) | no | dead upkeep | 1 |  |
| creature | `whirlpool_escape` | 5 | Control Water (`control_water`) | no | dead upkeep | 0 | the whirlpool is Control Water's |
| creature | `worn_by` | 1 | True Polymorph (`true_polymorph`) | no | dead upkeep | 1 |  |
| creature | `worn_warding_bond_ring` | 3 | Warding Bond (`warding_bond`) | no | dead upkeep | 3 |  |
| state | `animated_object_bodies` | 5 | Animate Objects (`animate_objects`) | no | dead upkeep | 0 |  |
| state | `animated_object_source_ids` | 2 | Animate Objects (`animate_objects`) | no | dead upkeep | 1 |  |
| state | `animated_object_sources` | 6 | Animate Objects (`animate_objects`) | no | dead upkeep | 0 | entries are never created; only .installed is written |
| state | `astral_projection_source_ids` | 2 | Astral Projection (`astral_projection`) | no | dead upkeep | 1 |  |
| state | `astral_projection_sources` | 4 | Astral Projection (`astral_projection`) | no | dead upkeep | 0 |  |
| state | `dream_spell_sources` | 12 | Dream (`dream`) | no | dead upkeep | 0 |  |
| state | `has_animated_objects` | 1 | Animate Objects (`animate_objects`) | no | dead upkeep | 1 |  |
| state | `has_arcane_hands` | 1 | Arcane Hand (`arcane_hand`) | no | dead upkeep | 1 |  |
| state | `has_move_earth` | 1 | Move Earth (`move_earth`) | no | dead upkeep | 1 |  |
| state | `mirage_geometry_bases` | 6 | Mirage Arcane (`mirage_arcane`) | no | dead upkeep | 0 |  |
| state | `mirage_source_ids` | 2 | Mirage Arcane (`mirage_arcane`) | no | dead upkeep | 1 |  |
| state | `mirage_sources` | 16 | Mirage Arcane (`mirage_arcane`) | no | dead upkeep | 0 |  |
| state | `move_earth_source_ids` | 2 | Move Earth (`move_earth`) | no | dead upkeep | 1 |  |
| state | `move_earth_sources` | 12 | Move Earth (`move_earth`) | no | dead upkeep | 0 |  |
| state | `pending_srd_action` | 1 | Mirage Arcane (`mirage_arcane`) | no | dead upkeep | 1 | read only by the Mirage Arcane hand-off |
| state | `simulacrum_repair_caster_ids` | 2 | Simulacrum (`simulacrum`) | no | dead upkeep | 1 |  |
| state | `spell_barrier_source_ids` | 2 | Wall of Force (`wall_of_force`) | no | dead upkeep | 1 | barrier records (Wall of Force, Forcecage); Disintegrate (in the catalogue) reads them only to end a Wall of Force |
| state | `spell_barrier_sources` | 26 | Wall of Force (`wall_of_force`) | no | dead upkeep | 0 | as above |
| state | `time_stop_source` | 10 | Time Stop (`time_stop`) | no | dead upkeep | 8 |  |
| creature | `timed_condition_deafened` | 1 |  |  | dead read | 1 | dead read, agreed for deletion in the batch |
| creature | `turn_effect_charmed` | 1 |  |  | dead read | 1 | dead read, agreed for deletion in the batch |
| creature | `turn_effect_deafened` | 1 |  |  | dead read | 1 | as above |
| creature | `turn_effect_frightened` | 1 |  |  | dead read | 1 | as above |
| creature | `turn_effect_prone` | 1 |  |  | dead read | 1 | as above |

| Verdict | Groups | Fields | Findings |
|---|---|---|---|
| fault | 12 | 36 | 29 |
| dead upkeep | 64 | 186 | 72 |
| dead read | 5 | 5 | 5 |
| all | 81 | 227 | 106 |

Four more groups are read and are written only by a spell outside the catalogue, so they aren't listed: `animated_turn_order` (copied from `animated_order`, which nothing sets), `contingency_prepared`, `prayer_cast_targets` and `travel_exile_targets`.

The check also finds two reads of the participant sheet's `languages`, which the sheet's schema doesn't declare (`derive_srd_control_character_facts`): a fault of the same sort, outside these groups.
