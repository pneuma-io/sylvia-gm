# Engine actions: input inventory

> **First pass, classifier-generated.** A name-based classifier wrote these rows. They are
> spot-checked, not reviewed one by one, until PR 7 makes the file generated from checked
> annotations.

Every input the Game Master can give each SRD Lite 0.3.29 Ruleset tool, and where its value will come from once [Engine actions](engine-actions.md) is done.

This is a first pass. A name-based classifier proposed each row from the tool schemas in
`rulesets/srd-lite/package-record.json`; rows were spot-checked, not all reviewed. In PR 6 part E
of the design, each row becomes an annotation on the input itself (`x-sylvia-gm-fact` or
`x-sylvia-gm-role`) and is checked against the runtime there. The build-time check then requires
one for every input. From PR 7 on, `cargo xtask srd-lite inventory` writes this file from those
annotations, and it must not be edited by hand.

## How to read it

- **Today:** `required`, `optional`, `hidden` (filled by the host) or `derived` (copied by the host).
- **After:**
  - **theatre of the mind only:** in a mapped scene, Sylvia measures it from the saved map. The GM
    gives it only when the scene has no map, and is refused, with the input named, if it's
    missing then.
  - **derived when saved:** Sylvia reads it from saved state (the character, a prepared creature,
    a recorded relationship). The GM gives it only when nothing is saved.
  - **always (caller):** a game-level choice: who, what, where or which option.
  - **always (GM rules):** a fact about the fiction that Sylvia doesn't model.
- **Why:** a reason id from the table at the end.

Inputs the host already fills (`hidden` or `derived` today) are counted, not listed.

## Summary

| Tool kind | Tools |
|---|---|
| Action tools (take an action, attack, cast, move, use a feature) | 91 |
| Turn and fight flow (start, advance, end) | 10 |
| Pending-state exits (complete, continue, release) | 9 |
| Recording and preparation (record a world fact, prepare a creature, change equipment) | 65 |
| Read-only | 9 |
| **Total public tools** | **184** |

Model-visible inputs, including each spell's own inputs:

| After | Inputs |
|---|---|
| theatre of the mind only (scene facts) | 234 |
| derived when saved (recorded facts) | 210 |
| always (caller's choice) | 1651 |
| always (GM rules) | 234 |

## Action tools


### `ability_check`

| Input | Today | After | Why |
|---|---|---|---|
| `ability` | required | always (caller) | C1 |
| `actor` | required | always (caller) | C2 |
| `advantage` | optional | always (GM rules) | A1 |
| `circumstantial_modifier` | required | always (GM rules) | A1 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `fear_source_in_sight` | optional | theatre of the mind only | S1 |
| `finding_target` | optional | always (caller) | C2 |
| `interaction_target` | optional | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `requires_hearing` | optional | always (GM rules) | A3 |
| `requires_sight` | optional | always (GM rules) | A3 |
| `skill` | optional | always (caller) | C1 |
| `target_number` | required | always (GM rules) | A3 |
| `tool` | optional | always (caller) | C1 |
| `use_glibness` | optional | always (caller) | C1 |

3 more filled by the host and never shown to the model.

### `activate_srd_weapon_set`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `lasting_state` | optional | always (caller) | C3 |
| `set_name` | required | always (caller) | C1 |

### `ask_srd_divination_question`

| Input | Today | After | Why |
|---|---|---|---|
| `answer_is_correct` | optional | always (GM rules) | A3 |
| `answer_reason` | optional | always (GM rules) | A3 |
| `answer_words` | required | always (caller) | C1 |
| `caster_state` | required | always (caller) | C3 |
| `question` | required | always (caller) | C1 |
| `spell` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `attack_srd_altered_natural_weapon`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `actor_state` | required | always (caller) | C3 |
| `advantage` | optional | always (GM rules) | A1 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `fear_source_in_sight` | required | theatre of the mind only | S1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_is_charmer` | required | derived when saved | R1 |
| `target_state` | required | always (caller) | C3 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `attack_srd_transformed_form`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `actor_state` | required | always (caller) | C3 |
| `advantage` | optional | always (GM rules) | A1 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `attack_name` | required | always (caller) | C1 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `fear_source_in_sight` | required | theatre of the mind only | S1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_is_charmer` | required | derived when saved | R1 |
| `target_state` | required | always (caller) | C3 |
| `use_multiattack` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `begin_srd_character_attack`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `advantage` | required | always (GM rules) | A1 |
| `attack_ability` | required | derived when saved | R1 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `attack_mode` | required | always (caller) | C1 |
| `attack_sequence` | required | always (GM rules) | A3 |
| `circumstantial_modifier` | required | always (GM rules) | A1 |
| `disadvantage` | required | always (GM rules) | A1 |
| `fear_source_in_sight` | required | theatre of the mind only | S1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `mounted` | required | derived when saved | R1 |
| `other_wielded_weapons` | optional | derived when saved | R2 |
| `request_after_hit_smite` | optional | always (caller) | C1 |
| `shillelagh_damage_type` | optional | always (caller) | C1 |
| `stunning_forego_save` | optional | always (caller) | C4 |
| `target` | required | always (caller) | C2 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_is_charmer` | required | derived when saved | R1 |
| `use_graze_on_miss` | required | always (caller) | C1 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `use_shillelagh_ability` | optional | always (caller) | C1 |
| `use_stunning_strike` | optional | always (caller) | C1 |
| `weapon` | optional | always (caller) | C1 |
| `weapon_hand` | optional | always (caller) | C1 |
| `wielding_two_handed` | optional | derived when saved | R2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `begin_srd_controlled_steed_phase`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `lasting_state` | optional | always (caller) | C3 |
| `rider_state` | required | always (caller) | C3 |
| `steed_state` | required | always (caller) | C3 |

### `begin_srd_creature_attack`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `advantage` | required | always (GM rules) | A1 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `attack_mode` | required | always (caller) | C1 |
| `attack_modifier` | required | derived when saved | R1 |
| `attack_name` | required | always (caller) | C1 |
| `attack_uses_weapon` | optional | derived when saved | R1 |
| `damage_expression` | required | derived when saved | R1 |
| `damage_modifier` | required | derived when saved | R1 |
| `damage_type` | required | always (caller) | C1 |
| `disadvantage` | required | always (GM rules) | A1 |
| `fear_source_in_sight` | required | theatre of the mind only | S1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `long_range` | required | derived when saved | R1 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `normal_range` | required | derived when saved | R1 |
| `request_after_hit_smite` | optional | always (caller) | C1 |
| `target` | required | always (caller) | C2 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_is_charmer` | required | derived when saved | R1 |
| `use_multiattack` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `begin_srd_extended_spell_action`

| Input | Today | After | Why |
|---|---|---|---|
| `all_targets_willing` | optional | derived when saved | R3 |
| `appearance_specs` | optional | always (caller) | C1 |
| `astral_anchor` | optional | always (caller) | C1 |
| `astral_companions` | optional | always (caller) | C1 |
| `caster` | optional | always (caller) | C2 |
| `caster_state` | required | always (caller) | C3 |
| `casting_mode` | optional | always (caller) | C1 |
| `contingent_effect_choice` | optional | always (caller) | C1 |
| `contingent_fact_tag` | optional | always (caller) | C1 |
| `contingent_hp_threshold` | optional | always (caller) | C1 |
| `contingent_material_item_ids` | optional | always (caller) | C1 |
| `contingent_recovery_item` | optional | always (caller) | C1 |
| `contingent_recovery_source_id` | optional | always (caller) | C1 |
| `contingent_slot_resource` | optional | always (caller) | C1 |
| `contingent_spell` | optional | always (caller) | C1 |
| `contingent_spell_grant` | optional | always (caller) | C1 |
| `contingent_trigger` | optional | always (caller) | C1 |
| `divination_subject` | optional | always (caller) | C1 |
| `divination_touch_uninterrupted` | optional | always (caller) | C1 |
| `information_familiar` | optional | always (caller) | C1 |
| `information_kind` | optional | always (caller) | C1 |
| `information_seen_close` | optional | always (caller) | C1 |
| `information_subject` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `mask_creature_type` | optional | derived when saved | R4 |
| `material_component_available` | optional | derived when saved | R2 |
| `material_item_ids` | optional | always (caller) | C1 |
| `material_target_count` | optional | always (GM rules) | A3 |
| `plant_growth_exclusions` | optional | always (caller) | C1 |
| `plant_growth_mode` | optional | always (caller) | C1 |
| `plant_growth_point` | optional | always (caller) | C1 |
| `prayer_targets` | optional | always (caller) | C2 |
| `slot_resource` | optional | always (caller) | C1 |
| `somatic_component_available` | optional | derived when saved | R2 |
| `spell` | required | always (caller) | C1 |
| `spell_grant` | optional | always (caller) | C1 |
| `spellbook_readable` | optional | derived when saved | R2 |
| `target` | optional | always (caller) | C2 |
| `target_character` | optional | always (caller) | C2 |
| `verbal_component_available` | optional | derived when saved | R2 |

2 more filled by the host and never shown to the model.

### `begin_srd_otherworldly_forced_movement`

| Input | Today | After | Why |
|---|---|---|---|
| `destination` | required | always (caller) | C1 |
| `lasting_state` | optional | always (caller) | C3 |
| `rider_state` | required | always (caller) | C3 |
| `steed_state` | required | always (caller) | C3 |

### `begin_srd_rest`

| Input | Today | After | Why |
|---|---|---|---|
| `activity` | required | always (GM rules) | A3 |
| `kind` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `target_state` | required | always (caller) | C3 |

1 more filled by the host and never shown to the model.

### `begin_srd_scene_fall`

| Input | Today | After | Why |
|---|---|---|---|
| `fall_cause` | required | always (GM rules) | A3 |
| `target_states` | required | always (caller) | C3 |

1 more filled by the host and never shown to the model.

### `begin_srd_spell_cast`

| Input | Today | After | Why |
|---|---|---|---|
| `all_targets_willing` | optional | derived when saved | R3 |
| `appearance_specs` | optional | always (caller) | C1 |
| `astral_anchor` | optional | always (caller) | C1 |
| `astral_companions` | optional | always (caller) | C1 |
| `caster` | optional | always (caller) | C2 |
| `caster_state` | required | always (caller) | C3 |
| `casting_mode` | optional | always (caller) | C1 |
| `contingent_effect_choice` | optional | always (caller) | C1 |
| `contingent_fact_tag` | optional | always (caller) | C1 |
| `contingent_hp_threshold` | optional | always (caller) | C1 |
| `contingent_material_item_ids` | optional | always (caller) | C1 |
| `contingent_recovery_item` | optional | always (caller) | C1 |
| `contingent_recovery_source_id` | optional | always (caller) | C1 |
| `contingent_slot_resource` | optional | always (caller) | C1 |
| `contingent_spell` | optional | always (caller) | C1 |
| `contingent_spell_grant` | optional | always (caller) | C1 |
| `contingent_trigger` | optional | always (caller) | C1 |
| `divination_contact_target` | optional | always (caller) | C1 |
| `divination_subject` | optional | always (caller) | C1 |
| `divination_touch_uninterrupted` | optional | always (caller) | C1 |
| `information_familiar` | optional | always (caller) | C1 |
| `information_kind` | optional | always (caller) | C1 |
| `information_seen_close` | optional | always (caller) | C1 |
| `information_subject` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `mask_creature_type` | optional | derived when saved | R4 |
| `material_component_available` | optional | derived when saved | R2 |
| `material_item_ids` | optional | always (caller) | C1 |
| `material_target_count` | optional | always (GM rules) | A3 |
| `plant_growth_exclusions` | optional | always (caller) | C1 |
| `plant_growth_mode` | optional | always (caller) | C1 |
| `plant_growth_point` | optional | always (caller) | C1 |
| `prayer_targets` | optional | always (caller) | C2 |
| `slot_resource` | optional | always (caller) | C1 |
| `somatic_component_available` | optional | derived when saved | R2 |
| `spell` | required | always (caller) | C1 |
| `spell_grant` | optional | always (caller) | C1 |
| `spellbook_readable` | optional | derived when saved | R2 |
| `target` | optional | always (caller) | C2 |
| `target_character` | optional | always (caller) | C2 |
| `verbal_component_available` | optional | derived when saved | R2 |

1 more filled by the host and never shown to the model.

### `check_srd_native_wight_ability`

| Input | Today | After | Why |
|---|---|---|---|
| `ability` | required | always (caller) | C1 |
| `actor_state` | required | always (caller) | C3 |
| `advantage` | optional | always (GM rules) | A1 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `skill` | optional | always (caller) | C1 |
| `target_number` | required | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `collect_srd_irresistible_dance`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |

2 more filled by the host and never shown to the model.

### `command_srd_summoned_creature`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C3 |
| `command` | required | always (caller) | C1 |
| `summon_state` | required | always (caller) | C3 |

1 more filled by the host and never shown to the model.

### `communicate_srd_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | optional | always (caller) | C2 |
| `advantage` | optional | always (GM rules) | A1 |
| `channel` | optional | always (caller) | C1 |
| `circumstantial_modifier` | optional | always (GM rules) | A1 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `hours_ago` | optional | always (GM rules) | A3 |
| `influence_skill` | optional | always (GM rules) | A3 |
| `information_about` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `language` | optional | always (caller) | C1 |
| `listener_state` | required | always (caller) | C3 |
| `perceived` | optional | always (GM rules) | A3 |
| `purpose` | optional | always (caller) | C1 |
| `speaker_state` | required | always (caller) | C3 |
| `target_number` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `control_srd_mage_hand`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C3 |
| `destination` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `mage_hand_caster_distance` | optional | theatre of the mind only | S2 |
| `mage_hand_clear_path` | optional | theatre of the mind only | S4 |
| `mage_hand_move_distance` | optional | theatre of the mind only | S2 |
| `mage_hand_object_contact` | optional | theatre of the mind only | S5 |
| `mage_hand_placement` | optional | always (caller) | C1 |
| `object_id` | optional | always (caller) | C1 |
| `operation` | required | always (caller) | C1 |
| `source_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `d20_test`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `advantage` | optional | always (GM rules) | A1 |
| `circumstantial_modifier` | required | always (GM rules) | A1 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `fear_source_in_sight` | optional | theatre of the mind only | S1 |
| `finding_target` | optional | always (caller) | C2 |
| `requires_hearing` | optional | always (GM rules) | A3 |
| `requires_sight` | optional | always (GM rules) | A3 |
| `skill` | required | always (caller) | C1 |
| `target_number` | required | always (GM rules) | A3 |
| `use_glibness` | optional | always (caller) | C1 |

12 more filled by the host and never shown to the model.

### `dash_combat_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C3 |
| `lasting_state` | optional | always (caller) | C3 |

1 more filled by the host and never shown to the model.

### `death_saving_throw`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `lasting_state` | optional | always (caller) | C3 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

### `dismiss_srd_divination_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C3 |
| `instance_id` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `spell` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `dismiss_srd_etherealness`

| Input | Today | After | Why |
|---|---|---|---|
| `cast_id` | optional | always (caller) | C1 |
| `caster_state` | required | always (caller) | C3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |

2 more filled by the host and never shown to the model.

### `dismiss_srd_illumination_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C3 |
| `spell` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `dismiss_srd_information_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C3 |
| `instance_id` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `spell` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `dismiss_srd_senses_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `spell` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `dismiss_srd_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `cast_id` | optional | always (caller) | C1 |
| `caster_state` | required | always (caller) | C3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |

2 more filled by the host and never shown to the model.

### `dismount_srd_otherworldly_steed`

| Input | Today | After | Why |
|---|---|---|---|
| `destination` | optional | always (caller) | C1 |
| `dismount_ground_supported` | optional | theatre of the mind only | S6 |
| `dismount_placement` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `lasting_state` | optional | always (caller) | C3 |
| `mount_clear_path` | optional | theatre of the mind only | S4 |
| `mount_current_plane` | optional | theatre of the mind only | S7 |
| `mount_distance_feet` | optional | theatre of the mind only | S2 |
| `mount_guardian_speed_halved` | optional | always (GM rules) | A3 |
| `mount_placement` | optional | always (caller) | C1 |
| `mount_same_plane` | optional | theatre of the mind only | S7 |
| `mount_space_unoccupied` | optional | theatre of the mind only | S8 |
| `rider_state` | required | always (caller) | C3 |
| `steed_state` | required | always (caller) | C3 |

### `disperse_srd_fog`

| Input | Today | After | Why |
|---|---|---|---|
| `area_id` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `wind_zone_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `end_concentration`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C3 |

2 more filled by the host and never shown to the model.

### `escape_srd_grapple_action`

| Input | Today | After | Why |
|---|---|---|---|
| `ability` | required | always (caller) | C1 |
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C3 |
| `advantage` | optional | always (GM rules) | A1 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `hand_force_id` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |

2 more filled by the host and never shown to the model.

### `escape_srd_nonmagical_restraint`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `restraint` | required | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `escape_srd_web`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | optional | always (caller) | C2 |
| `actor_state` | required | always (caller) | C3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `source_id` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `help_srd_ability_check_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C3 |
| `ally_state` | required | derived when saved | R3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `skill` | optional | always (caller) | C1 |
| `tool` | optional | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `help_srd_attack_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C3 |
| `ally_state` | required | derived when saved | R3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `target_distance` | required | theatre of the mind only | S2 |
| `target_state` | required | always (caller) | C3 |

2 more filled by the host and never shown to the model.

### `hide_srd_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `advantage` | required | always (GM rules) | A1 |
| `circumstantial_modifier` | required | always (GM rules) | A1 |
| `cover` | required | theatre of the mind only | S9 |
| `disadvantage` | required | always (GM rules) | A1 |
| `enemy_states` | optional | derived when saved | R3 |
| `enemy_within_5_feet` | required | theatre of the mind only | S5 |
| `heavily_obscured` | required | theatre of the mind only | S10 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `outside_enemy_line_of_sight` | required | theatre of the mind only | S1 |

3 more filled by the host and never shown to the model.

### `influence_srd_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `advantage` | required | always (GM rules) | A1 |
| `circumstantial_modifier` | required | always (GM rules) | A1 |
| `disadvantage` | required | always (GM rules) | A1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `skill` | required | always (caller) | C1 |
| `target_number` | required | always (GM rules) | A3 |

4 more filled by the host and never shown to the model.

### `mount_srd_otherworldly_steed`

| Input | Today | After | Why |
|---|---|---|---|
| `dismount_ground_supported` | optional | theatre of the mind only | S6 |
| `dismount_placement` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `lasting_state` | optional | always (caller) | C3 |
| `mount_clear_path` | optional | theatre of the mind only | S4 |
| `mount_current_plane` | optional | theatre of the mind only | S7 |
| `mount_distance_feet` | optional | theatre of the mind only | S2 |
| `mount_guardian_speed_halved` | optional | always (GM rules) | A3 |
| `mount_placement` | optional | always (caller) | C1 |
| `mount_same_plane` | optional | theatre of the mind only | S7 |
| `mount_space_unoccupied` | optional | theatre of the mind only | S8 |
| `rider_state` | required | always (caller) | C3 |
| `steed_state` | required | always (caller) | C3 |

### `move_srd_scene_creature`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `celestial_entry_choices` | optional | always (caller) | C1 |
| `destination` | required | always (caller) | C1 |
| `difficult_terrain` | optional | theatre of the mind only | S3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `lasting_state` | optional | always (caller) | C3 |
| `mode` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `operate_srd_information_proxy`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C3 |
| `destination` | optional | always (caller) | C1 |
| `modality` | optional | always (GM rules) | A3 |
| `spell` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `prepare_srd_coordinate_opportunity`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `attack_ability` | optional | derived when saved | R1 |
| `attack_modifier` | optional | derived when saved | R1 |
| `damage_dice_count` | optional | derived when saved | R1 |
| `damage_die_size` | optional | derived when saved | R1 |
| `damage_modifier` | optional | derived when saved | R1 |
| `damage_type` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `lasting_state` | optional | always (caller) | C3 |
| `mounted` | optional | derived when saved | R1 |
| `other_wielded_weapons` | optional | derived when saved | R2 |
| `reactor_state` | required | always (caller) | C3 |
| `take_reaction` | required | always (caller) | C1 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `weapon` | optional | always (caller) | C1 |
| `wielding_two_handed` | optional | derived when saved | R2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

### `resolve_adjudicated_creature_attack`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `advantage` | required | always (GM rules) | A1 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `attack_mode` | required | always (caller) | C1 |
| `attack_modifier` | required | derived when saved | R1 |
| `attack_name` | required | always (caller) | C1 |
| `attack_uses_weapon` | optional | derived when saved | R1 |
| `damage_expression` | required | derived when saved | R1 |
| `damage_modifier` | required | derived when saved | R1 |
| `damage_type` | required | always (caller) | C1 |
| `disadvantage` | required | always (GM rules) | A1 |
| `fear_source_in_sight` | required | theatre of the mind only | S1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `long_range` | required | derived when saved | R1 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `normal_range` | required | derived when saved | R1 |
| `target` | required | always (caller) | C2 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_is_charmer` | required | derived when saved | R1 |
| `use_multiattack` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `resolve_combat_attack`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `advantage` | required | always (GM rules) | A1 |
| `attack_ability` | required | derived when saved | R1 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `attack_mode` | required | always (caller) | C1 |
| `attack_sequence` | required | always (GM rules) | A3 |
| `circumstantial_modifier` | required | always (GM rules) | A1 |
| `disadvantage` | required | always (GM rules) | A1 |
| `fear_source_in_sight` | required | theatre of the mind only | S1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `lasting_state` | optional | always (caller) | C3 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `mounted` | required | derived when saved | R1 |
| `other_wielded_weapons` | optional | derived when saved | R2 |
| `shillelagh_damage_type` | optional | always (caller) | C1 |
| `stunning_forego_save` | optional | always (caller) | C4 |
| `target` | required | always (caller) | C2 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_is_charmer` | required | derived when saved | R1 |
| `use_graze_on_miss` | required | always (caller) | C1 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `use_shillelagh_ability` | optional | always (caller) | C1 |
| `use_stunning_strike` | optional | always (caller) | C1 |
| `weapon` | optional | always (caller) | C1 |
| `weapon_hand` | optional | always (caller) | C1 |
| `wielding_two_handed` | optional | derived when saved | R2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

1 more filled by the host and never shown to the model.

### `resolve_combat_attack_followup`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `advantage` | required | always (GM rules) | A1 |
| `attack_ability` | required | derived when saved | R1 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `attack_mode` | required | always (caller) | C1 |
| `attack_sequence` | required | always (GM rules) | A3 |
| `circumstantial_modifier` | required | always (GM rules) | A1 |
| `disadvantage` | required | always (GM rules) | A1 |
| `fear_source_in_sight` | required | theatre of the mind only | S1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `mounted` | required | derived when saved | R1 |
| `other_wielded_weapons` | optional | derived when saved | R2 |
| `shillelagh_damage_type` | optional | always (caller) | C1 |
| `stunning_forego_save` | optional | always (caller) | C4 |
| `target` | required | always (caller) | C2 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_is_charmer` | required | derived when saved | R1 |
| `use_graze_on_miss` | required | always (caller) | C1 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `use_shillelagh_ability` | optional | always (caller) | C1 |
| `use_stunning_strike` | optional | always (caller) | C1 |
| `weapon` | optional | always (caller) | C1 |
| `weapon_hand` | optional | always (caller) | C1 |
| `wielding_two_handed` | optional | derived when saved | R2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `resolve_monk_bonus_strike`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `advantage` | optional | always (GM rules) | A1 |
| `attack_ability` | optional | derived when saved | R1 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `distance` | required | theatre of the mind only | S2 |
| `effect` | required | always (GM rules) | A3 |
| `fear_source_in_sight` | required | theatre of the mind only | S1 |
| `hand_free` | optional | derived when saved | R2 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `open_hand_effect` | optional | always (caller) | C1 |
| `open_hand_forego_save` | optional | always (caller) | C4 |
| `open_hand_push_feet` | optional | always (caller) | C1 |
| `other_wielded_weapons` | optional | derived when saved | R2 |
| `sequence` | required | always (GM rules) | A3 |
| `stunning_forego_save` | optional | always (caller) | C4 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_forego_save` | optional | always (caller) | C4 |
| `target_is_charmer` | required | derived when saved | R1 |
| `target_save_ability` | optional | always (GM rules) | A3 |
| `target_state` | required | always (caller) | C3 |
| `unarmed_damage_type` | optional | always (caller) | C1 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `use_stunning_strike` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

3 more filled by the host and never shown to the model.

### `resolve_opportunity_attack`

| Input | Today | After | Why |
|---|---|---|---|
| `advantage` | required | always (GM rules) | A1 |
| `attack_uses_weapon` | optional | derived when saved | R1 |
| `disadvantage` | required | always (GM rules) | A1 |
| `fear_source_in_sight` | required | theatre of the mind only | S1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `stunning_forego_save` | optional | always (caller) | C4 |
| `target_is_charmer` | required | derived when saved | R1 |
| `use_stunning_strike` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `resolve_srd_condition_saving_throw`

| Input | Today | After | Why |
|---|---|---|---|
| `ability` | required | always (caller) | C1 |
| `circumstantial_modifier` | optional | always (GM rules) | A1 |
| `condition` | required | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `source_save_dc` | required | derived when saved | R1 |
| `source_state_id` | optional | always (caller) | C1 |
| `target` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `resolve_srd_control_activity`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `completed` | required | always (GM rules) | A3 |
| `completion_evidence` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `source_id` | required | always (caller) | C1 |
| `task_kind` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `resolve_srd_control_order`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `blocked_route` | optional | theatre of the mind only | S4 |
| `caster_state` | required | always (caller) | C3 |
| `destination` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `mode` | optional | always (caller) | C1 |
| `safe_route` | required | theatre of the mind only | S4 |
| `shortest_route` | required | theatre of the mind only | S4 |
| `source_id` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `resolve_srd_fall`

| Input | Today | After | Why |
|---|---|---|---|
| `advantage` | optional | always (GM rules) | A1 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `distance` | required | theatre of the mind only | S2 |
| `fear_source_in_sight` | optional | theatre of the mind only | S1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `landing` | optional | always (GM rules) | A3 |
| `reaction` | optional | always (caller) | C1 |
| `target_state` | required | always (caller) | C3 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

1 more filled by the host and never shown to the model.

### `resolve_srd_fear_turn`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `can_flee` | required | always (GM rules) | A3 |
| `destination` | optional | always (caller) | C1 |
| `flee_distance` | optional | theatre of the mind only | S2 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `moves_away` | optional | always (caller) | C1 |
| `route_blocked` | optional | theatre of the mind only | S4 |
| `safe_route` | required | theatre of the mind only | S4 |
| `visible_fear_casters` | optional | theatre of the mind only | S1 |

2 more filled by the host and never shown to the model.

### `resolve_srd_scene_relation`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `target_state` | required | always (caller) | C3 |

2 more filled by the host and never shown to the model.

### `resolve_srd_sight`

| Input | Today | After | Why |
|---|---|---|---|
| `ability` | optional | always (caller) | C1 |
| `advantage` | optional | always (GM rules) | A1 |
| `circumstantial_modifier` | optional | always (GM rules) | A1 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `distance` | required | theatre of the mind only | S2 |
| `lighting` | required | theatre of the mind only | S10 |
| `magically_transformed` | optional | always (GM rules) | A3 |
| `npc_modifier` | optional | derived when saved | R4 |
| `observer` | optional | always (caller) | C2 |
| `observer_state` | required | always (caller) | C3 |
| `obstruction` | required | theatre of the mind only | S3 |
| `subject_ethereal` | optional | always (caller) | C1 |
| `subject_invisible` | optional | always (caller) | C1 |
| `subject_state` | optional | always (caller) | C3 |
| `target_number` | optional | always (GM rules) | A3 |
| `test` | optional | always (caller) | C1 |
| `visual_illusion` | optional | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `resolve_srd_summon_breath`

| Input | Today | After | Why |
|---|---|---|---|
| `breath_apex` | optional | always (caller) | C1 |
| `breath_direction` | optional | always (caller) | C1 |
| `breath_include_origin` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `use_multiattack` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `resolve_unarmed_opportunity_attack`

| Input | Today | After | Why |
|---|---|---|---|
| `advantage` | optional | always (GM rules) | A1 |
| `attack_ability` | optional | derived when saved | R1 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `effect` | required | always (GM rules) | A3 |
| `fear_source_in_sight` | required | theatre of the mind only | S1 |
| `hand_free` | optional | derived when saved | R2 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `other_wielded_weapons` | optional | derived when saved | R2 |
| `stunning_forego_save` | optional | always (caller) | C4 |
| `target_forego_save` | optional | always (caller) | C4 |
| `target_is_charmer` | required | derived when saved | R1 |
| `target_save_ability` | optional | always (GM rules) | A3 |
| `unarmed_damage_type` | optional | always (caller) | C1 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `use_stunning_strike` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `resolve_unarmed_strike`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `advantage` | optional | always (GM rules) | A1 |
| `attack_ability` | optional | derived when saved | R1 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `distance` | required | theatre of the mind only | S2 |
| `effect` | required | always (GM rules) | A3 |
| `fear_source_in_sight` | required | theatre of the mind only | S1 |
| `hand_free` | optional | derived when saved | R2 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `other_wielded_weapons` | optional | derived when saved | R2 |
| `request_after_hit_smite` | optional | always (caller) | C1 |
| `stunning_forego_save` | optional | always (caller) | C4 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_forego_save` | optional | always (caller) | C4 |
| `target_is_charmer` | required | derived when saved | R1 |
| `target_save_ability` | optional | always (GM rules) | A3 |
| `target_state` | required | always (caller) | C3 |
| `unarmed_damage_type` | optional | always (caller) | C1 |
| `use_altered_natural_weapon` | optional | always (caller) | C1 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `use_stunning_strike` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

3 more filled by the host and never shown to the model.

### `restore_srd_resource`

| Input | Today | After | Why |
|---|---|---|---|
| `amount` | required | always (caller) | C5 |
| `hit_die_class` | optional | always (caller) | C5 |
| `resource` | required | always (caller) | C5 |
| `target` | required | always (caller) | C2 |

### `search_srd_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `advantage` | required | always (GM rules) | A1 |
| `circumstantial_modifier` | required | always (GM rules) | A1 |
| `disadvantage` | required | always (GM rules) | A1 |
| `finding_target` | optional | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `skill` | required | always (caller) | C1 |
| `target_number` | required | always (GM rules) | A3 |
| `target_state` | optional | always (caller) | C3 |

4 more filled by the host and never shown to the model.

### `shake_srd_sleeping_creature`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `target_distance` | required | theatre of the mind only | S2 |
| `target_state` | required | always (caller) | C3 |

2 more filled by the host and never shown to the model.

### `speak_srd_truth_zone`

| Input | Today | After | Why |
|---|---|---|---|
| `statement` | required | always (caller) | C1 |
| `statement_kind` | required | always (caller) | C1 |
| `target_state` | required | always (caller) | C3 |

1 more filled by the host and never shown to the model.

### `spend_combat_movement`

| Input | Today | After | Why |
|---|---|---|---|
| `difficult_terrain` | required | theatre of the mind only | S3 |
| `distance` | required | theatre of the mind only | S2 |
| `end_in_air` | optional | theatre of the mind only | S6 |
| `fear_source_in_sight` | optional | theatre of the mind only | S1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `lasting_state` | optional | always (caller) | C3 |
| `movement_kind` | optional | always (caller) | C1 |
| `running_start` | optional | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `spend_srd_bonus_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C3 |
| `bonus_action` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `spend_srd_reaction`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C3 |
| `reaction` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `spend_srd_resource`

| Input | Today | After | Why |
|---|---|---|---|
| `amount` | required | always (caller) | C5 |
| `hit_die_class` | optional | always (caller) | C5 |
| `resource` | required | always (caller) | C5 |
| `target` | required | always (caller) | C2 |

### `stabilize_character`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | optional | always (caller) | C3 |
| `advantage` | optional | always (GM rules) | A1 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `medicine_modifier` | required | derived when saved | R4 |
| `target` | required | always (caller) | C2 |

2 more filled by the host and never shown to the model.

### `stabilize_srd_creature`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `advantage` | optional | always (GM rules) | A1 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `medicine_modifier` | required | derived when saved | R4 |
| `target` | required | always (caller) | C2 |

### `study_srd_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `advantage` | required | always (GM rules) | A1 |
| `circumstantial_modifier` | required | always (GM rules) | A1 |
| `disadvantage` | required | always (GM rules) | A1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `skill` | required | always (caller) | C1 |
| `target_number` | required | always (GM rules) | A3 |

4 more filled by the host and never shown to the model.

### `take_disengage_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |

2 more filled by the host and never shown to the model.

### `take_dodge_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |

2 more filled by the host and never shown to the model.

### `take_srd_otherworldly_steed_action`

| Input | Today | After | Why |
|---|---|---|---|
| `action` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `steed_state` | required | always (caller) | C3 |

### `take_srd_short_rest_hit_die`

| Input | Today | After | Why |
|---|---|---|---|
| `hit_die_class` | optional | always (caller) | C1 |
| `target_state` | required | always (caller) | C3 |

### `transfer_srd_attack_mark`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `source_id` | required | always (caller) | C1 |
| `target_state` | required | always (caller) | C3 |

1 more filled by the host and never shown to the model.

### `traverse_srd_tree_stride`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `destination` | required | always (caller) | C1 |
| `destination_subject` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `origin_subject` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `trigger_opportunity_attack`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `attack_ability` | optional | derived when saved | R1 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `attack_modifier` | optional | derived when saved | R1 |
| `damage_dice_count` | optional | derived when saved | R1 |
| `damage_die_size` | optional | derived when saved | R1 |
| `damage_modifier` | optional | derived when saved | R1 |
| `damage_type` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `mounted` | optional | derived when saved | R1 |
| `other_wielded_weapons` | optional | derived when saved | R2 |
| `reactor_state` | required | always (caller) | C3 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `weapon` | optional | always (caller) | C1 |
| `wielding_two_handed` | optional | derived when saved | R2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

1 more filled by the host and never shown to the model.

### `unbound_d20_test`

| Input | Today | After | Why |
|---|---|---|---|
| `ability_modifier` | required | derived when saved | R1 |
| `advantage` | optional | always (GM rules) | A1 |
| `circumstantial_modifier` | required | always (GM rules) | A1 |
| `disadvantage` | optional | always (GM rules) | A1 |
| `forego_save` | optional | always (caller) | C4 |
| `kind` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `proficiency_bonus` | required | derived when saved | R1 |
| `proficiency_factor` | required | always (GM rules) | A3 |
| `target_number` | required | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `use_monk_focus_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `companion` | optional | always (caller) | C2 |
| `feature` | required | always (caller) | C1 |
| `spend_focus` | required | always (caller) | C1 |
| `temporary_hp_choice` | optional | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `use_monk_wholeness_of_body`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |

2 more filled by the host and never shown to the model.

### `use_srd_action_surge`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |

2 more filled by the host and never shown to the model.

### `use_srd_dragon_breath`

| Input | Today | After | Why |
|---|---|---|---|
| `breath_apex` | optional | always (caller) | C1 |
| `breath_direction` | optional | always (caller) | C1 |
| `breath_include_origin` | optional | always (caller) | C1 |
| `breather_state` | required | always (caller) | C3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |

1 more filled by the host and never shown to the model.

### `use_srd_native_mummy_glare`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `target_state` | required | always (caller) | C3 |
| `use_multiattack` | optional | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `use_srd_native_wight_life_drain`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `target_state` | required | always (caller) | C3 |
| `use_multiattack` | optional | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `use_srd_second_wind`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |

2 more filled by the host and never shown to the model.

### `use_srd_steed_fell_glare`

| Input | Today | After | Why |
|---|---|---|---|
| `established_same_plane` | optional | theatre of the mind only | S7 |
| `established_target_distance` | optional | theatre of the mind only | S2 |
| `established_target_visible` | optional | theatre of the mind only | S1 |
| `steed_state` | required | always (caller) | C3 |
| `target_state` | required | always (caller) | C3 |

1 more filled by the host and never shown to the model.

### `use_srd_steed_fey_step`

| Input | Today | After | Why |
|---|---|---|---|
| `destination` | optional | always (caller) | C1 |
| `established_destination` | optional | theatre of the mind only | S6 |
| `established_distance` | optional | theatre of the mind only | S2 |
| `established_environment_source_ids` | optional | theatre of the mind only | S6 |
| `established_plane` | optional | theatre of the mind only | S6 |
| `established_same_plane` | optional | theatre of the mind only | S7 |
| `established_space_unoccupied` | optional | theatre of the mind only | S8 |
| `steed_state` | required | always (caller) | C3 |

1 more filled by the host and never shown to the model.

### `use_srd_steed_healing_touch`

| Input | Today | After | Why |
|---|---|---|---|
| `established_same_plane` | optional | theatre of the mind only | S7 |
| `established_target_distance` | optional | theatre of the mind only | S2 |
| `steed_state` | required | always (caller) | C3 |
| `target_state` | required | always (caller) | C3 |

1 more filled by the host and never shown to the model.

### `violate_srd_geas`

| Input | Today | After | Why |
|---|---|---|---|
| `action_evidence` | required | always (GM rules) | A3 |
| `directly_counter` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `source_id` | required | always (caller) | C1 |
| `target_state` | required | always (caller) | C3 |

1 more filled by the host and never shown to the model.

## Turn and fight flow


### `advance_combat_encounter_turn`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `lasting_state` | optional | always (caller) | C3 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

1 more filled by the host and never shown to the model.

### `advance_group_combat_encounter_turn`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `advance_srd_lasting_time`

| Input | Today | After | Why |
|---|---|---|---|
| `elapsed_rounds` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `advance_stable_recovery`

| Input | Today | After | Why |
|---|---|---|---|
| `elapsed_hours` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `target` | required | always (caller) | C2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

### `begin_combat_turn`

| Input | Today | After | Why |
|---|---|---|---|
| `environment_incendiary_direction` | optional | always (caller) | C1 |
| `hound_bite_choices` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `end_combat_encounter`

| Input | Today | After | Why |
|---|---|---|---|
| `end_reason` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `lasting_state` | optional | always (caller) | C3 |
| `self_restoration` | optional | always (GM rules) | A3 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

### `end_combat_turn`

| Input | Today | After | Why |
|---|---|---|---|
| `celestial_light_choices` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `lasting_state` | optional | always (caller) | C3 |
| `self_restoration` | optional | always (GM rules) | A3 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

1 more filled by the host and never shown to the model.

### `finish_srd_monster_turn`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `start_combat_encounter_entities`

| Input | Today | After | Why |
|---|---|---|---|
| `combat_scenes` | optional | always (GM rules) | A3 |
| `first_actor` | required | always (caller) | C2 |
| `first_surprised` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `second_actor` | required | always (caller) | C2 |
| `second_surprised` | required | always (caller) | C1 |
| `tie_winner` | required | always (caller) | C1 |
| `uncanny_metabolism_users` | optional | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `start_group_combat_encounter`

| Input | Today | After | Why |
|---|---|---|---|
| `combat_scenes` | optional | always (GM rules) | A3 |
| `combatants` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `uncanny_metabolism_users` | optional | always (caller) | C1 |

1 more filled by the host and never shown to the model.

## Pending-state exits


### `choose_srd_chromatic_orb_leap`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_can_see_target` | optional | theatre of the mind only | S1 |
| `caster_state` | required | always (caller) | C3 |
| `close_enemy_can_see_caster` | optional | theatre of the mind only | S1 |
| `close_enemy_incapacitated` | optional | derived when saved | R1 |
| `cover` | optional | theatre of the mind only | S9 |
| `enemy_within_5_feet` | optional | theatre of the mind only | S5 |
| `jump_distance` | optional | theatre of the mind only | S2 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `pending_action_id` | required | always (caller) | C1 |
| `target` | optional | always (caller) | C2 |
| `target_can_see_caster` | optional | theatre of the mind only | S1 |
| `target_distance` | optional | theatre of the mind only | S2 |

1 more filled by the host and never shown to the model.

### `complete_srd_coordinate_movement`

| Input | Today | After | Why |
|---|---|---|---|
| `continue_movement` | required | always (caller) | C1 |
| `lasting_state` | optional | always (caller) | C3 |

### `complete_srd_pending_action`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `pending_action_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `complete_srd_rest`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `target_character` | optional | always (caller) | C2 |
| `target_state` | required | always (caller) | C3 |

1 more filled by the host and never shown to the model.

### `continue_srd_extended_spell_action`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C3 |
| `divination_touch_uninterrupted` | optional | always (caller) | C1 |
| `elapsed_rounds` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `material_component_available` | optional | derived when saved | R2 |
| `somatic_component_available` | optional | derived when saved | R2 |
| `spellbook_readable` | optional | derived when saved | R2 |
| `uninterrupted` | optional | always (GM rules) | A3 |
| `verbal_component_available` | optional | derived when saved | R2 |

2 more filled by the host and never shown to the model.

### `continue_srd_spell_cast`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C3 |
| `divination_touch_uninterrupted` | optional | always (caller) | C1 |
| `elapsed_rounds` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `material_component_available` | optional | derived when saved | R2 |
| `somatic_component_available` | optional | derived when saved | R2 |
| `spellbook_readable` | optional | derived when saved | R2 |
| `uninterrupted` | optional | always (GM rules) | A3 |
| `verbal_component_available` | optional | derived when saved | R2 |

1 more filled by the host and never shown to the model.

### `pause_srd_controlled_steed_phase`

| Input | Today | After | Why |
|---|---|---|---|
| `rider_state` | required | always (caller) | C3 |
| `steed_state` | required | always (caller) | C3 |

### `release_srd_unresolved_spell_cast`

| Input | Today | After | Why |
|---|---|---|---|
| `pending_action_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `resolve_srd_otherworldly_mount_balance`

| Input | Today | After | Why |
|---|---|---|---|
| `destination` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `lasting_state` | optional | always (caller) | C3 |
| `pending_action_id` | required | always (caller) | C1 |
| `rider_state` | required | always (caller) | C3 |
| `steed_state` | required | always (caller) | C3 |

## Recording and preparation tools


### `admit_srd_native_wight_rise_language`

| Input | Today | After | Why |
|---|---|---|---|
| `corpse_state` | required | always (caller) | C5 |
| `other_language` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `award_srd_advancement`

| Input | Today | After | Why |
|---|---|---|---|
| `award_id` | required | always (caller) | C5 |
| `character` | required | always (caller) | C2 |
| `character_state` | required | always (caller) | C5 |
| `evidence` | required | always (caller) | C5 |
| `xp` | required | always (caller) | C5 |

### `change_srd_character_shield`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `item` | required | always (caller) | C5 |
| `lasting_state` | optional | always (caller) | C5 |

### `change_srd_equipment`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `item` | required | always (caller) | C5 |
| `known_spell_effect` | optional | always (caller) | C5 |
| `slot` | required | always (caller) | C5 |
| `witness_state_ids` | optional | always (caller) | C5 |

3 more filled by the host and never shown to the model.

### `change_srd_transformation`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C5 |
| `appearance` | optional | always (caller) | C5 |
| `form_id` | optional | always (caller) | C5 |
| `known_spell_effect` | optional | always (caller) | C5 |
| `option` | optional | always (caller) | C5 |
| `same_basic_shape` | optional | always (caller) | C5 |
| `same_size` | optional | always (caller) | C5 |
| `seen_before` | optional | always (caller) | C5 |
| `source_forms` | optional | always (caller) | C5 |
| `source_ids` | optional | always (caller) | C5 |
| `target_character` | optional | always (caller) | C5 |

2 more filled by the host and never shown to the model.

### `establish_srd_lite_steed_healing_proximity`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C3 |
| `distance_feet` | required | theatre of the mind only | S2 |
| `lasting_state` | optional | always (caller) | C3 |
| `same_plane` | required | theatre of the mind only | S7 |
| `steed_state` | required | always (caller) | C3 |

### `level_up_srd_character`

| Input | Today | After | Why |
|---|---|---|---|
| `build` | required | always (caller) | C5 |
| `character` | required | always (caller) | C2 |
| `character_state` | required | always (caller) | C5 |
| `choices_summary` | required | always (caller) | C5 |
| `class_id` | required | always (caller) | C5 |
| `hp_method` | required | always (caller) | C5 |

### `prepare_srd_creature`

| Input | Today | After | Why |
|---|---|---|---|
| `armor_class` | required | always (caller) | C5 |
| `cantrip_scaling_level` | optional | always (caller) | C5 |
| `challenge_rating_eighths` | optional | always (caller) | C5 |
| `charisma_save` | optional | always (caller) | C5 |
| `charisma_score` | optional | always (caller) | C5 |
| `constitution_save` | optional | always (caller) | C5 |
| `constitution_score` | optional | always (caller) | C5 |
| `creature_id` | required | always (caller) | C5 |
| `creature_type` | optional | always (caller) | C5 |
| `damage_immunities` | optional | always (caller) | C5 |
| `damage_resistances` | optional | always (caller) | C5 |
| `damage_vulnerabilities` | optional | always (caller) | C5 |
| `dexterity_save` | optional | always (caller) | C5 |
| `dexterity_score` | optional | always (caller) | C5 |
| `equipment` | optional | always (caller) | C5 |
| `flying_speed` | optional | always (caller) | C5 |
| `hit_points` | required | always (caller) | C5 |
| `initiative_modifier` | required | always (caller) | C5 |
| `intelligence_save` | optional | always (caller) | C5 |
| `intelligence_score` | optional | always (caller) | C5 |
| `inventory` | optional | always (caller) | C5 |
| `melee_reach` | optional | always (caller) | C5 |
| `multiattack` | optional | always (caller) | C5 |
| `name` | required | always (caller) | C5 |
| `native_hit_dice_count` | optional | always (caller) | C5 |
| `native_hit_die_size` | optional | always (caller) | C5 |
| `proficiency_bonus` | optional | always (caller) | C5 |
| `saving_throw_proficiencies` | optional | always (caller) | C5 |
| `size_rank` | required | always (caller) | C5 |
| `skill_checks` | optional | always (caller) | C5 |
| `skill_proficiencies` | optional | always (caller) | C5 |
| `source` | required | always (caller) | C5 |
| `speed` | required | always (caller) | C5 |
| `spell_attack_bonus` | optional | always (caller) | C5 |
| `spell_component_exemptions` | optional | always (caller) | C5 |
| `spell_materials` | optional | always (caller) | C5 |
| `spell_save_dc` | optional | always (caller) | C5 |
| `spellcasting_ability` | optional | always (caller) | C5 |
| `spellcasting_modifier` | optional | always (caller) | C5 |
| `spells` | optional | always (caller) | C5 |
| `strength_save` | optional | always (caller) | C5 |
| `strength_score` | optional | always (caller) | C5 |
| `wisdom_save` | optional | always (caller) | C5 |
| `wisdom_score` | optional | always (caller) | C5 |

### `prepare_srd_spell_object`

| Input | Today | After | Why |
|---|---|---|---|
| `durability` | required | always (caller) | C5 |
| `magic_status` | optional | always (caller) | C5 |
| `material` | required | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |
| `size` | required | always (caller) | C5 |

### `prepare_srd_spells`

| Input | Today | After | Why |
|---|---|---|---|
| `caster` | required | always (caller) | C2 |
| `caster_state` | required | always (caller) | C5 |
| `source` | required | always (caller) | C5 |
| `spellbook_available` | optional | always (caller) | C5 |
| `spells` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `prepare_srd_weapon_set`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C5 |
| `lasting_state` | optional | always (caller) | C5 |
| `loadout` | required | always (caller) | C5 |

### `record_srd_actor_base_size`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_banishment_plane`

| Input | Today | After | Why |
|---|---|---|---|
| `creature_type` | required | always (caller) | C5 |
| `destination_subjects` | required | always (caller) | C5 |

### `record_srd_body_vessel`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C5 |
| `interior_feet` | required | always (caller) | C5 |
| `lasting_state` | optional | always (caller) | C5 |
| `material_item_id` | required | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |
| `sealed` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_contingency_world_fact`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C5 |
| `fact_tag` | required | always (caller) | C5 |
| `known_spell_effect` | optional | always (caller) | C5 |

2 more filled by the host and never shown to the model.

### `record_srd_control_held_items`

| Input | Today | After | Why |
|---|---|---|---|
| `held_attack_names` | optional | always (caller) | C5 |
| `held_items` | required | always (caller) | C5 |
| `target_state` | required | always (caller) | C5 |

### `record_srd_creature_relationship`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C5 |
| `attitude` | required | always (caller) | C5 |
| `is_ally` | optional | always (caller) | C5 |
| `toward_state` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_creature_skill_checks`

| Input | Today | After | Why |
|---|---|---|---|
| `skill_checks` | required | always (caller) | C5 |
| `target_state` | required | always (caller) | C5 |

### `record_srd_cursed_item`

| Input | Today | After | Why |
|---|---|---|---|
| `attuned` | required | always (caller) | C5 |
| `item` | required | always (caller) | C5 |
| `target_state` | required | always (caller) | C5 |

### `record_srd_deceased_body`

| Input | Today | After | Why |
|---|---|---|---|
| `body_available` | required | always (caller) | C5 |
| `death_tick` | required | always (caller) | C5 |
| `living_creature_type` | required | always (caller) | C5 |
| `mouth_present` | optional | always (caller) | C5 |
| `name` | required | always (caller) | C5 |
| `old_age` | required | always (caller) | C5 |
| `soul_willing` | required | always (caller) | C5 |
| `target_state` | required | always (caller) | C5 |
| `thawed` | optional | always (caller) | C5 |
| `vital_parts_present` | required | always (caller) | C5 |

### `record_srd_demiplane_room_knowledge`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C5 |
| `nature_and_contents_known` | required | always (caller) | C5 |
| `room_id` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_earth_material`

| Input | Today | After | Why |
|---|---|---|---|
| `geometry_id` | required | always (caller) | C5 |
| `material` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_find_path_location`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_plane` | optional | always (caller) | C5 |
| `actor_state` | required | always (caller) | C5 |
| `familiar` | required | always (caller) | C5 |
| `location_name` | required | always (caller) | C5 |
| `location_plane` | optional | always (caller) | C5 |
| `location_subject` | required | always (caller) | C5 |
| `specific` | required | always (caller) | C5 |
| `stationary` | required | always (caller) | C5 |

2 more filled by the host and never shown to the model.

### `record_srd_find_path_routes`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C5 |
| `current_place` | required | always (caller) | C5 |
| `current_plane` | required | always (caller) | C5 |
| `destination_subject` | required | always (caller) | C5 |
| `direction` | required | always (caller) | C5 |
| `distance_feet` | required | always (caller) | C5 |
| `lasting_state` | optional | always (caller) | C5 |
| `routes` | required | always (caller) | C5 |
| `source_id` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_food_and_drink`

| Input | Today | After | Why |
|---|---|---|---|
| `drink` | required | always (caller) | C5 |
| `food` | required | always (caller) | C5 |
| `nonmagical` | required | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |
| `poisoned` | required | always (caller) | C5 |
| `rotten` | required | always (caller) | C5 |

### `record_srd_hand_sized_form`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C5 |
| `extent` | required | always (caller) | C5 |
| `fiction` | required | always (caller) | C5 |
| `form_id` | required | always (caller) | C5 |
| `kind` | required | always (caller) | C5 |

### `record_srd_imprisonment_statuette`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C5 |
| `depicts_target` | required | always (caller) | C5 |
| `material_id` | required | always (caller) | C5 |
| `target_state` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_information_world_facts`

| Input | Today | After | Why |
|---|---|---|---|
| `candidates` | required | always (caller) | C5 |
| `caster_state` | required | always (caller) | C5 |
| `coverage_feet` | required | always (caller) | C5 |
| `current_place` | required | always (caller) | C5 |
| `current_plane` | required | always (caller) | C5 |
| `spell` | required | always (caller) | C5 |

### `record_srd_levitate_object_looseness`

| Input | Today | After | Why |
|---|---|---|---|
| `loose` | required | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |

### `record_srd_levitate_surface_grip`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C5 |
| `contact_point` | required | always (caller) | C5 |
| `contact_within_reach` | required | always (caller) | C5 |
| `face` | required | always (caller) | C5 |
| `source_id` | required | always (caller) | C5 |
| `surface_id` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_life_event`

| Input | Today | After | Why |
|---|---|---|---|
| `description` | optional | always (caller) | C5 |
| `end_tick` | required | always (caller) | C5 |
| `event_id` | required | always (caller) | C5 |
| `start_tick` | required | always (caller) | C5 |
| `target_state` | required | always (caller) | C5 |
| `window_only` | optional | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_lite_exploration_object`

| Input | Today | After | Why |
|---|---|---|---|
| `carried_by` | optional | always (caller) | C5 |
| `extent` | required | always (caller) | C5 |
| `fiction` | required | always (caller) | C5 |
| `lasting_state` | optional | always (caller) | C5 |
| `movement` | optional | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |
| `size_rank` | required | always (caller) | C5 |
| `visibility` | optional | always (caller) | C5 |
| `worn_by` | optional | always (caller) | C5 |

### `record_srd_lite_steed_disappearance_facts`

| Input | Today | After | Why |
|---|---|---|---|
| `established_cargo_drop` | optional | always (caller) | C5 |
| `established_clear_descent` | optional | always (caller) | C5 |
| `established_feather_relations` | optional | always (caller) | C5 |
| `established_landing_supported` | required | always (caller) | C5 |
| `established_plane` | required | always (caller) | C5 |
| `established_rider_current_placement` | optional | always (caller) | C5 |
| `established_rider_fall_distance` | optional | always (caller) | C5 |
| `established_rider_landing` | optional | always (caller) | C5 |
| `established_steed_placement` | required | always (caller) | C5 |
| `lasting_state` | optional | always (caller) | C5 |
| `steed_state` | required | always (caller) | C5 |

### `record_srd_local_weather_forecast`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C5 |
| `forecast` | required | always (caller) | C5 |

### `record_srd_magic_jar_container`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C5 |
| `lasting_state` | optional | always (caller) | C5 |
| `material_item_id` | required | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_map_time_of_day`

| Input | Today | After | Why |
|---|---|---|---|
| `phase` | required | always (caller) | C5 |
| `plane` | required | always (caller) | C5 |

### `record_srd_minor_world_subject`

| Input | Today | After | Why |
|---|---|---|---|
| `exposed` | optional | always (caller) | C5 |
| `held_open` | optional | always (caller) | C5 |
| `kind` | required | always (caller) | C5 |
| `lit` | optional | always (caller) | C5 |
| `nonliving` | required | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |

### `record_srd_native_wight_body_destruction`

| Input | Today | After | Why |
|---|---|---|---|
| `corpse_state` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_object_access`

| Input | Today | After | Why |
|---|---|---|---|
| `barred` | required | always (caller) | C5 |
| `closed` | required | always (caller) | C5 |
| `locks` | required | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |
| `object_kind` | required | always (caller) | C5 |
| `stuck` | required | always (caller) | C5 |

### `record_srd_object_attachment`

| Input | Today | After | Why |
|---|---|---|---|
| `fixed_to_surface` | required | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_object_break`

| Input | Today | After | Why |
|---|---|---|---|
| `break_id` | required | always (caller) | C5 |
| `break_max` | required | always (caller) | C5 |
| `break_min` | required | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |

### `record_srd_object_container`

| Input | Today | After | Why |
|---|---|---|---|
| `capacity_gallons` | required | always (caller) | C5 |
| `food_capacity_pounds` | optional | always (caller) | C5 |
| `food_pounds` | optional | always (caller) | C5 |
| `is_open` | required | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |
| `water_gallons` | required | always (caller) | C5 |

### `record_srd_object_holder`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C5 |
| `held_as` | required | always (caller) | C5 |
| `known_spell_effect` | optional | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_object_material`

| Input | Today | After | Why |
|---|---|---|---|
| `magical` | optional | always (caller) | C5 |
| `material` | required | always (caller) | C5 |
| `materials` | optional | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |
| `raw_stock` | required | always (caller) | C5 |

### `record_srd_object_utility_facts`

| Input | Today | After | Why |
|---|---|---|---|
| `inventory_item` | optional | always (caller) | C5 |
| `manufactured` | required | always (caller) | C5 |
| `metal` | required | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |
| `object_kind` | required | always (caller) | C5 |
| `weight_pounds` | required | always (caller) | C5 |

### `record_srd_ordinary_flame`

| Input | Today | After | Why |
|---|---|---|---|
| `burning` | optional | always (caller) | C5 |
| `exposed` | required | always (caller) | C5 |
| `flammability` | optional | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |

### `record_srd_planar_patron`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C5 |
| `lasting_state` | optional | always (caller) | C5 |
| `loyal_actor_ids` | required | always (caller) | C5 |
| `patron_id` | required | always (caller) | C5 |
| `patron_name` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_reverse_gravity_anchoring`

| Input | Today | After | Why |
|---|---|---|---|
| `anchored` | required | always (caller) | C5 |
| `fall_direction` | optional | always (caller) | C5 |
| `fall_distance` | optional | always (caller) | C5 |
| `fall_obstacle_id` | optional | always (caller) | C5 |
| `grabbable` | required | always (caller) | C5 |
| `subject` | required | always (caller) | C5 |

### `record_srd_rope_length`

| Input | Today | After | Why |
|---|---|---|---|
| `length_feet` | required | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |

### `record_srd_scene_hand_occupancy`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C5 |
| `hand_capacity` | required | always (caller) | C5 |
| `holdings` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_scene_sight_origin`

| Input | Today | After | Why |
|---|---|---|---|
| `lasting_state` | optional | always (caller) | C5 |
| `observer_state` | required | always (caller) | C5 |
| `offset` | required | always (caller) | C5 |

### `record_srd_secret_chest_components`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C5 |
| `chest_id` | required | always (caller) | C5 |
| `chest_material_id` | required | always (caller) | C5 |
| `known_spell_effect` | optional | always (caller) | C5 |
| `replica_id` | required | always (caller) | C5 |
| `replica_material_id` | required | always (caller) | C5 |

2 more filled by the host and never shown to the model.

### `record_srd_severed_body_part`

| Input | Today | After | Why |
|---|---|---|---|
| `part_id` | required | always (caller) | C5 |
| `part_name` | required | always (caller) | C5 |
| `target_state` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_soul_disposition`

| Input | Today | After | Why |
|---|---|---|---|
| `free` | required | always (caller) | C5 |
| `target_state` | required | always (caller) | C5 |
| `willing` | required | always (caller) | C5 |

### `record_srd_spell_material_object`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C5 |
| `material_item_id` | required | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |

### `record_srd_telekinesis_object_size`

| Input | Today | After | Why |
|---|---|---|---|
| `object_id` | required | always (caller) | C5 |
| `size` | required | always (caller) | C5 |

### `record_srd_teleport_destination`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C5 |
| `destination_subject` | required | always (caller) | C5 |
| `familiarity` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_teleport_similar_area`

| Input | Today | After | Why |
|---|---|---|---|
| `destination_subject` | required | always (caller) | C5 |
| `similar_subject` | required | always (caller) | C5 |

### `record_srd_water_body`

| Input | Today | After | Why |
|---|---|---|---|
| `body_category` | optional | always (caller) | C5 |
| `flow` | required | always (caller) | C5 |
| `geometry_id` | required | always (caller) | C5 |
| `terrain_flow_direction` | optional | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_water_vehicle`

| Input | Today | After | Why |
|---|---|---|---|
| `object_id` | required | always (caller) | C5 |
| `size` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `record_srd_wind_flame_protection`

| Input | Today | After | Why |
|---|---|---|---|
| `object_id` | required | always (caller) | C5 |
| `protected` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `set_srd_illumination_cover`

| Input | Today | After | Why |
|---|---|---|---|
| `covered` | required | always (caller) | C5 |
| `known_spell_effect` | optional | always (caller) | C5 |
| `object_id` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `set_srd_respiration`

| Input | Today | After | Why |
|---|---|---|---|
| `choking` | optional | always (caller) | C5 |
| `known_spell_effect` | optional | always (caller) | C5 |
| `medium` | required | always (caller) | C5 |
| `target_character` | optional | always (caller) | C5 |
| `target_state` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `set_srd_rest_activity`

| Input | Today | After | Why |
|---|---|---|---|
| `activity` | required | always (caller) | C5 |
| `known_spell_effect` | optional | always (caller) | C5 |
| `target_state` | required | always (caller) | C5 |

1 more filled by the host and never shown to the model.

### `update_srd_carried_inventory`

| Input | Today | After | Why |
|---|---|---|---|
| `updates` | required | always (caller) | C5 |

## Read-only tools


### `inspect_srd_minor_world_effects`

| Input | Today | After | Why |
|---|---|---|---|
| `subject` | required | always (caller) | C1 |

### `observe_srd_information_proxy`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `observer_state` | required | always (caller) | C3 |
| `proxy_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `query_srd_information_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C3 |
| `current_place` | optional | always (caller) | C1 |
| `current_plane` | optional | theatre of the mind only | S7 |
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `mode` | optional | always (caller) | C1 |
| `spell` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `query_srd_thunderwave_sound`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A2 |
| `listener_state` | required | always (caller) | C3 |

1 more filled by the host and never shown to the model.

### `read_srd_carried_item_size`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `item` | required | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `read_srd_creature_attitude`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C3 |
| `toward_state` | required | always (caller) | C3 |

1 more filled by the host and never shown to the model.

### `read_srd_passive_perception`

| Input | Today | After | Why |
|---|---|---|---|
| `base_passive_perception` | optional | derived when saved | R4 |
| `target_state` | required | always (caller) | C3 |

### `read_srd_transformed_appearance`

| Input | Today | After | Why |
|---|---|---|---|
| `distance` | required | theatre of the mind only | S2 |
| `observer_state` | required | always (caller) | C3 |
| `target_state` | required | always (caller) | C3 |

1 more filled by the host and never shown to the model.

### `read_srd_truth_zone_outcomes`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C3 |
| `outcome_offset` | optional | always (caller) | C1 |
| `source_id` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

## Spells

The five casting tools (`begin_srd_spell_action`, `cast_spell`, `cast_spell_outside_combat`, `cast_srd_reaction_spell`, `begin_srd_after_hit_smite`) share one argument contract: inputs every spell may take, then each spell's own. The model reads a spell's envelope with `read_tool_arguments`.

### Inputs every spell may take

| Input | After | Why |
|---|---|---|
| `advantage` | always (GM rules) | A1 |
| `all_attack_targets_have_clear_path` | theatre of the mind only | S4 |
| `all_targets_have_clear_path` | theatre of the mind only | S4 |
| `area_object_targets` | always (caller) | C1 |
| `attack_targets_unable_to_see_caster` | theatre of the mind only | S1 |
| `attack_targets_within_5_feet` | theatre of the mind only | S5 |
| `blinded_targets` | always (caller) | C1 |
| `caster` | always (caller) | C2 |
| `caster_can_hear_target` | theatre of the mind only | S1 |
| `caster_can_see_all_targets` | theatre of the mind only | S1 |
| `caster_can_see_target` | theatre of the mind only | S1 |
| `caster_can_touch_all_targets` | theatre of the mind only | S5 |
| `caster_can_touch_target` | theatre of the mind only | S5 |
| `caster_state` | always (caller) | C3 |
| `caster_unseen_attack_targets` | theatre of the mind only | S1 |
| `casting_mode` | always (caller) | C1 |
| `charisma_targets` | always (caller) | C1 |
| `close_enemy_can_see_caster` | theatre of the mind only | S1 |
| `close_enemy_incapacitated` | derived when saved | R1 |
| `cover` | theatre of the mind only | S9 |
| `created_actor_clear_path` | theatre of the mind only | S4 |
| `created_actor_distance` | theatre of the mind only | S2 |
| `created_actor_placement` | always (caller) | C1 |
| `created_actor_space_unoccupied` | theatre of the mind only | S8 |
| `created_actor_space_visible` | theatre of the mind only | S1 |
| `deafened_targets` | always (caller) | C1 |
| `dexterity_targets` | always (caller) | C1 |
| `disadvantage` | always (GM rules) | A1 |
| `dream_messenger` | always (caller) | C1 |
| `enemy_within_5_feet` | theatre of the mind only | S5 |
| `force_target` | always (caller) | C2 |
| `forego_save_targets` | always (caller) | C4 |
| `half_cover_targets` | theatre of the mind only | S9 |
| `intelligence_targets` | always (caller) | C1 |
| `known_spell_effect` | always (GM rules) | A2 |
| `mage_hand_caster_distance` | theatre of the mind only | S2 |
| `mage_hand_clear_path` | theatre of the mind only | S4 |
| `mage_hand_move_distance` | theatre of the mind only | S2 |
| `mage_hand_object_contact` | theatre of the mind only | S5 |
| `mage_hand_placement` | always (caller) | C1 |
| `material_item_ids` | always (caller) | C1 |
| `object_component_ids` | always (caller) | C1 |
| `origin_distance` | theatre of the mind only | S2 |
| `origin_has_clear_path` | theatre of the mind only | S4 |
| `shatter_object_targets` | always (caller) | C1 |
| `slot_resource` | always (caller) | C1 |
| `somatic_component_available` | derived when saved | R2 |
| `spell_grant` | always (caller) | C1 |
| `strength_targets` | always (caller) | C1 |
| `target` | always (caller) | C2 |
| `target_character` | always (caller) | C2 |
| `target_distance` | theatre of the mind only | S2 |
| `targets` | always (caller) | C2 |
| `targets_max_distance` | theatre of the mind only | S2 |
| `three_quarters_cover_targets` | theatre of the mind only | S9 |
| `verbal_component_available` | derived when saved | R2 |
| `wisdom_targets` | always (caller) | C1 |
| `wish_target` | always (caller) | C2 |

### Each spell's own inputs

| Spell | Theatre of the mind only | Derived when saved | Caller's choice | GM rules |
|---|---|---|---|---|
| acid_arrow | `target_can_see_caster` (S1), `witness_state_ids` (S3) | `material_component_available` (R2) | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| acid_splash | `witness_state_ids` (S3) | – | `environment_origin` (C1), `known_area` (C1), `thunderwave_unsecured_objects` (C1) | – |
| aid | – | `material_component_available` (R2) | – | – |
| alter_self | – | `all_targets_willing` (R3), `target_willing` (R3) | `transformation_appearance` (C1), `transformation_form` (C1), `transformation_forms` (C1), `transformation_option` (C1), `transformation_same_basic_shape` (C1) | `transformation_accept_temporary_hp` (A3), `transformation_equipment` (A3), `transformation_same_size` (A3), `transformation_seen_before` (A3) |
| arcane_eye | `information_lighting` (S10) | `material_component_available` (R2) | `information_kind` (C1), `information_position` (C1), `information_sense` (C1), `information_subject` (C1) | – |
| aura_of_life | – | – | – | – |
| bane | – | `material_component_available` (R2) | – | – |
| beacon_of_hope | `all_targets_in_area` (S6) | `all_targets_willing` (R3), `calm_allies` (R3), `target_willing` (R3) | `calm_indifference_targets` (C2) | `actor_spell_weapon` (A3), `calm_indifferent_toward` (A3) |
| befuddlement | `witness_state_ids` (S3) | `material_component_available` (R2) | – | – |
| bless | – | `material_component_available` (R2) | – | – |
| blight | `witness_state_ids` (S3) | – | – | – |
| blindness_deafness | – | – | – | – |
| blur | – | `all_targets_willing` (R3), `target_willing` (R3) | – | – |
| burning_hands | `witness_state_ids` (S3) | – | `environment_origin` (C1), `instant_area_apex` (C1), `instant_area_direction` (C1), `instant_area_include_origin` (C1), `known_area` (C1), `thunderwave_unsecured_objects` (C1) | – |
| chain_lightning | `witness_state_ids` (S3) | `material_component_available` (R2) | `thunderwave_unsecured_objects` (C1) | – |
| charm_monster | – | `caster_allies` (R3), `fighting_caster_targets` (R3) | – | – |
| chill_touch | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| chromatic_orb | `target_can_see_caster` (S1), `witness_state_ids` (S3) | `material_component_available` (R2) | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| circle_of_death | `witness_state_ids` (S3) | `material_component_available` (R2) | `environment_origin` (C1), `known_area` (C1), `thunderwave_unsecured_objects` (C1) | – |
| cloud_of_daggers | – | – | `environment_origin` (C1), `known_area` (C1) | – |
| command | – | `caster_allies` (R3) | `activity_words` (C1), `command` (C1), `geas_command` (C1) | – |
| commune | – | `all_targets_willing` (R3), `material_component_available` (R2) | `message_words` (C1) | – |
| cone_of_cold | `witness_state_ids` (S3) | `material_component_available` (R2) | `thunderwave_unsecured_objects` (C1) | – |
| contact_other_plane | – | `all_targets_willing` (R3), `spellbook_readable` (R2) | `message_words` (C1) | – |
| counterspell | – | – | `reaction_trigger_id` (C1) | – |
| cure_wounds | – | – | – | – |
| darkvision | – | `all_targets_willing` (R3), `material_component_available` (R2), `target_willing` (R3) | – | – |
| daylight | – | – | `illumination_color` (C1), `illumination_object` (C1), `illumination_position` (C1) | – |
| death_ward | – | – | – | – |
| disintegrate | `witness_state_ids` (S3) | `material_component_available` (R2) | `disintegrate_source_id` (C1), `disintegrate_source_kind` (C1) | – |
| dispel_magic | – | – | `recovery_choice` (C1), `recovery_effect` (C1), `recovery_item` (C1), `recovery_position` (C1), `recovery_source_id` (C1), `recovery_surface` (C1) | – |
| dissonant_whispers | `witness_state_ids` (S3) | – | – | – |
| divine_smite | – | – | `rider_pending_action_id` (C1) | – |
| dragons_breath | – | `material_component_available` (R2), `target_willing` (R3) | `selected_damage_type` (C1) | – |
| eldritch_blast | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C2), `minor_elementals_damage_type` (C1), `object_target_id` (C1) | – |
| enhance_ability | – | `all_targets_willing` (R3), `material_component_available` (R2) | – | – |
| etherealness | – | `all_targets_willing` (R3) | – | – |
| false_life | – | `material_component_available` (R2) | – | – |
| fear | – | `fighting_caster_targets` (R3), `material_component_available` (R2), `sleepless_targets` (R4) | `environment_origin` (C1), `instant_area_apex` (C1), `instant_area_direction` (C1), `instant_area_include_origin` (C1), `known_area` (C1) | – |
| find_steed | `created_actor_lighting` (S10) | `created_creature_type` (R4) | `created_actor_height` (C1), `created_actor_position` (C1), `created_individual_id` (C1) | `return_created_individual` (A3) |
| finger_of_death | `witness_state_ids` (S3) | – | – | – |
| fire_bolt | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C2), `minor_elementals_damage_type` (C1), `object_target_id` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | `fire_bolt_object_facts` (A3) |
| fire_shield | `all_targets_in_area` (S6) | `calm_allies` (R3), `material_component_available` (R2) | `actor_spell_choice` (C1), `calm_indifference_targets` (C2) | `actor_spell_weapon` (A3), `actor_spell_weapon_hand` (A3), `calm_indifferent_toward` (A3) |
| fire_storm | `witness_state_ids` (S3) | – | `fire_storm_cubes` (C1), `known_area` (C1), `thunderwave_unsecured_objects` (C1) | – |
| fireball | `witness_state_ids` (S3) | `material_component_available` (R2) | `environment_origin` (C1), `known_area` (C1), `thunderwave_unsecured_objects` (C1) | – |
| flame_strike | `witness_state_ids` (S3) | `material_component_available` (R2) | `environment_origin` (C1), `ice_storm_ground_zone_ids` (C1), `known_area` (C1) | – |
| fly | – | `all_targets_willing` (R3), `material_component_available` (R2), `target_willing` (R3) | – | – |
| fog_cloud | – | – | `environment_origin` (C1), `known_area` (C1) | – |
| foresight | `all_targets_in_area` (S6) | `all_targets_willing` (R3), `calm_allies` (R3), `material_component_available` (R2), `target_willing` (R3) | `calm_indifference_targets` (C2) | `actor_spell_weapon` (A3), `calm_indifferent_toward` (A3) |
| freedom_of_movement | `all_targets_in_area` (S6) | `all_targets_willing` (R3), `calm_allies` (R3), `material_component_available` (R2), `target_willing` (R3) | `calm_indifference_targets` (C2) | `actor_spell_weapon` (A3), `calm_indifferent_toward` (A3) |
| freezing_sphere | `witness_state_ids` (S3) | `material_component_available` (R2) | `thunderwave_unsecured_objects` (C1) | – |
| geas | – | `caster_allies` (R3) | `activity_words` (C1), `command` (C1), `geas_command` (C1) | `geas_suicidal` (A3) |
| greater_restoration | – | `material_component_available` (R2) | `recovery_choice` (C1), `recovery_effect` (C1), `recovery_item` (C1), `recovery_position` (C1), `recovery_source_id` (C1), `recovery_surface` (C1) | – |
| guardian_of_faith | `created_actor_lighting` (S10) | – | `created_actor_height` (C1), `created_actor_position` (C1), `force_id` (C1) | – |
| guidance | – | `target_willing` (R3) | `selected_skill` (C1) | – |
| guiding_bolt | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| harm | `witness_state_ids` (S3) | – | – | – |
| heal | – | – | `selected_restoration_condition` (C1) | – |
| healing_word | – | – | – | – |
| hex | – | `material_component_available` (R2) | – | `rider_ability` (A3) |
| hold_monster | – | `material_component_available` (R2) | – | – |
| hold_person | – | `material_component_available` (R2) | – | – |
| hunter_s_mark | – | – | – | `rider_ability` (A3) |
| hunters_mark | – | – | – | `rider_ability` (A3) |
| ice_knife | `target_can_see_caster` (S1) | `material_component_available` (R2) | – | – |
| ice_storm | `witness_state_ids` (S3) | `material_component_available` (R2) | `environment_origin` (C1), `ice_storm_ground_zone_ids` (C1), `known_area` (C1) | – |
| inflict_wounds | `witness_state_ids` (S3) | – | – | – |
| insect_plague | – | `material_component_available` (R2) | `environment_origin` (C1), `known_area` (C1) | – |
| legend_lore | – | `all_targets_willing` (R3), `material_component_available` (R2) | `divination_gm_answer` (C1), `divination_subject` (C1), `divination_subject_famous` (C1), `message_words` (C1) | – |
| lesser_restoration | – | – | `selected_restoration_condition` (C1) | – |
| light | `created_actor_lighting` (S10), `illusion_lighting` (S10), `mansion_lighting` (S10), `minor_same_plane` (S7), `phantom_steed_lighting` (S10), `rope_trick_lighting` (S10) | `created_creature_type` (R4), `dream_messenger_willing` (R3), `mask_creature_type` (R4), `mask_willing` (R3), `material_component_available` (R2), `teleport_holder_willing` (R3) | `alarm_mode` (C1), `animated_actor_ids` (C1), `animated_bodies` (C1), `animated_bones` (C1), `animated_mode` (C1), `appearance_cube_min` (C1), `appearance_description` (C1), `appearance_position` (C1), `appearance_smell` (C1), `appearance_sound` (C1), `appearance_specs` (C1), `appearance_tactile_kind` (C1), `appearance_terrain_kind` (C1), `awaken_language` (C1), `awaken_plant_form` (C1), `awaken_subject` (C1), `barrier_exterior_color` (C1), `barrier_interior_light` (C1), `barrier_subject` (C1), `body_vessel_id` (C1), `circle_depiction_depth` (C1), `clone_age` (C1), `created_actor_position` (C1), `created_individual_id` (C1), `created_undead_actor_ids` (C1), `created_undead_bodies` (C1), `created_undead_form` (C1), `created_undead_mode` (C1), `demiplane_door_depth` (C1), `demiplane_door_height` (C1), `demiplane_door_width` (C1), `demiplane_face` (C1), `demiplane_material` (C1), `demiplane_room` (C1), `demiplane_surface_id` (C1), `demiplane_wall_thickness` (C1), `divination_connection_item_id` (C1), `divination_described_by_acquaintance` (C1), `divination_destination` (C1), `divination_event_tick` (C1), `divination_existing_knowledge` (C1), `divination_gm_answer` (C1), `divination_known_beyond_barrier` (C1), `divination_nature_facts` (C1), `divination_nature_setting` (C1), `divination_omen` (C1), `divination_recipient_description` (C1), `divination_scry_connection` (C1), `divination_scry_kind` (C1), `divination_scry_knowledge` (C1), `divination_subject` (C1), `divination_subject_familiar` (C1), `divination_subject_famous` (C1), `divination_subject_met` (C1), `divination_target_knows_caster` (C1), `divination_thought_mode` (C1), `divination_touch_uninterrupted` (C1), `divination_visited_location` (C1), `dream_environment` (C1), `dream_message_words` (C1), `dream_terrifying` (C1), `earthquake_fissure_axis` (C1), `earthquake_fissure_edges` (C1), `earthquake_fissure_offsets` (C1), `earthquake_fissures` (C1), `earthquake_point` (C1), `earthquake_structures` (C1), `environment_cylinder_face` (C1), `environment_element` (C1), `environment_fire_ring_diameter` (C1), `environment_fire_wall_length` (C1), `environment_fire_wall_shape` (C1), `environment_fire_wall_side` (C1), `environment_flood_rise` (C1), `environment_force_targets` (C1), `environment_ice_push_side` (C1), `environment_include_origin` (C1), `environment_origin` (C1), `environment_pack_id` (C1), `environment_redirect_direction` (C1), `environment_spirit_appearance` (C1), `environment_thorn_wall_length` (C1), `environment_thorn_wall_shape` (C1), `environment_trench_axis` (C1), `environment_trench_width` (C1), `environment_unaffected_targets` (C1), `environment_wall_axis` (C1), `environment_wall_length` (C1), `environment_water_effect` (C1), `environment_water_geometry_id` (C1), `environment_water_side` (C1), `environment_wave_direction` (C1), `environment_weather_direction` (C1), `environment_weather_precipitation_change` (C1), `environment_weather_temperature_change` (C1), `environment_weather_wind_change` (C1), `environment_web_anchor_ids` (C1), `environment_web_layer` (C1), `environment_whirlpool_top_diameter` (C1), `environment_wind_wall_height` (C1), `environment_wind_wall_length` (C1), `environment_wind_wall_thickness` (C1), `familiar_form_id` (C1), `force_id` (C1), `force_on_ground` (C1), `force_position` (C1), `gate_depiction_depth` (C1), `gate_destination_subject` (C1), `gate_diameter` (C1), `gate_front` (C1), `gate_id` (C1), `glyph_damage_type` (C1), `glyph_diameter` (C1), `gravity_grab_actors` (C1), `gravity_grab_objects` (C1), `gravity_origin` (C1), `guards_wards_corridors` (C1), `guards_wards_designations` (C1), `guards_wards_height` (C1), `guards_wards_lamps` (C1), `guards_wards_mouths` (C1), `guards_wards_origin` (C1), `guards_wards_other_effect` (C1), `guards_wards_password` (C1), `guards_wards_stairs` (C1), `gust_direction` (C1), `gust_height` (C1), `gust_include_origin` (C1), `hallow_effect_types` (C1), `hallow_extra` (C1), `hallow_origin` (C1), `hallow_radius` (C1), `hallow_ward_types` (C1), `heated_object_id` (C1), `illumination_color` (C1), `illumination_combined` (C1), `illumination_object` (C1), `illumination_points` (C1), `illumination_position` (C1), `illusion_description` (C1), `illusion_minor_mode` (C1), `illusion_opaque` (C1), `illusion_performance_seconds` (C1), `illusion_position` (C1), `illusion_size` (C1), `illusion_smell` (C1), `illusion_sound` (C1), `illusion_sound_volume` (C1), `illusion_subject_kind` (C1), `illusion_temperature` (C1), `illusion_trigger` (C1), `illusion_trigger_modality` (C1), `information_familiar` (C1), `information_kind` (C1), `information_obvious_place` (C1), `information_position` (C1), `information_seen_close` (C1), `information_sense` (C1), `information_subject` (C1), `insect_form` (C1), `known_area` (C1), `levitate_rise` (C1), `levitate_subject` (C1), `magic_zone_origin` (C1), `magic_zone_shape` (C1), `magic_zone_side` (C1), `mansion_banquet` (C1), `mansion_designated` (C1), `mansion_door_depth` (C1), `mansion_floor_cells` (C1), `mansion_furnishings` (C1), `mansion_id` (C1), `mansion_servants` (C1), `mansion_wall_thickness` (C1), `mask_chosen_creatures` (C1), `mask_end_after_rounds` (C1), `mask_end_description` (C1), `mask_object_aura` (C1), `mask_school` (C1), `mask_subject` (C1), `meld_stone_subject` (C1), `message_words` (C1), `minor_color` (C1), `minor_cube_face` (C1), `minor_description` (C1), `minor_earth_material` (C1), `minor_earth_mode` (C1), `minor_elementals_damage_type` (C1), `minor_form_id` (C1), `minor_mode` (C1), `minor_object_id` (C1), `minor_operation` (C1), `minor_output_id` (C1), `minor_point` (C1), `minor_retire_source_id` (C1), `minor_scent` (C1), `minor_water_mode` (C1), `mirage_corner` (C1), `mirage_description` (C1), `mirage_ground_mode` (C1), `mirage_side_feet` (C1), `mirage_smell` (C1), `mirage_sound` (C1), `mirage_structures` (C1), `mirage_tactile_kind` (C1), `mirage_terrain_changes` (C1), `mirage_terrain_kind` (C1), `mouth_delivery_seconds` (C1), `mouth_words` (C1), `object_break_id` (C1), `object_cells` (C1), `object_container_ids` (C1), `object_craft` (C1), `object_cube_face` (C1), `object_designated_creatures` (C1), `object_extent` (C1), `object_fabricate_layout` (C1), `object_form` (C1), `object_hinges` (C1), `object_latches` (C1), `object_materials` (C1), `object_mode` (C1), `object_output_id` (C1), `object_password` (C1), `object_point` (C1), `object_quantity` (C1), `object_shape` (C1), `object_target_id` (C1), `passwall_depth` (C1), `passwall_face` (C1), `passwall_height` (C1), `passwall_surface_id` (C1), `passwall_width` (C1), `path_location` (C1), `phantasm_damage_appearance` (C1), `phantasm_dangerous` (C1), `phantom_equipment_extents` (C1), `phantom_rider` (C1), `phantom_saddle_height` (C1), `phantom_steed_appearance` (C1), `phantom_steed_height` (C1), `phantom_steed_id` (C1), `phantom_steed_position` (C1), `planar_ally` (C1), `planar_ally_position` (C1), `planar_patron` (C1), `plant_growth_exclusions` (C1), `plant_growth_mode` (C1), `plant_growth_point` (C1), `prismatic_wall_axis` (C1), `prismatic_wall_designations` (C1), `prismatic_wall_height` (C1), `prismatic_wall_length` (C1), `prismatic_wall_origin` (C1), `project_image_location` (C1), `reaction_trigger_id` (C1), `requested_ally_name` (C1), `rope_trick_door_depth` (C1), `rope_trick_floor_cells` (C1), `rope_trick_id` (C1), `rope_trick_rope` (C1), `rope_trick_wall_thickness` (C1), `script_apparent` (C1), `script_handwriting` (C1), `script_language` (C1), `script_original` (C1), `script_readers` (C1), `script_surface` (C1), `secret_chest_ethereal_anchor` (C1), `secret_chest_id` (C1), `secret_chest_replica` (C1), `secure_area_floor_length` (C1), `secure_area_floor_width` (C1), `secure_area_origin` (C1), `secure_area_password` (C1), `secure_area_reverse` (C1), `secure_area_security` (C1), `secure_area_side` (C1), `secure_area_types` (C1), `simulacrum_friends` (C1), `simulacrum_pile` (C1), `solid_wall_axis` (C1), `solid_wall_origin` (C1), `supply_hand_form_id` (C1), `supply_output_id` (C1), `supply_point` (C1), `symbol_effect` (C1), `telekinesis_destination` (C1), `telekinesis_operation` (C1), `telekinesis_subject` (C1), `teleport_object_subject` (C1), `travel_companion_destination` (C1), `travel_destination` (C1), `travel_destination_subject` (C1), `travel_exploration_destinations` (C1), `travel_origin_subject` (C1), `travel_prepare_sanctuary` (C1), `trigger_anchor` (C1), `trigger_anchor_kind` (C1), `trigger_approach_feet` (C1), `trigger_creature_types` (C1), `trigger_description` (C1), `trigger_events` (C1), `trigger_extent` (C1), `trigger_password` (C1), `trigger_position` (C1), `tsunami_axis` (C1), `tsunami_height` (C1), `tsunami_length` (C1), `tsunami_origin` (C1), `tsunami_thickness` (C1), `utility_form_id` (C1), `utility_object_id` (C1), `utility_operation` (C1), `utility_output_id` (C1), `utility_point` (C1), `utility_sapphire_id` (C1), `ward_chosen` (C1), `wish_spell` (C1) | `fire_bolt_object_facts` (A3), `magic_jar_container` (A3), `mouth_repeat` (A3), `return_created_individual` (A3) |
| lightning_bolt | `witness_state_ids` (S3) | `material_component_available` (R2) | `environment_origin` (C1), `instant_area_apex` (C1), `instant_area_direction` (C1), `instant_area_height` (C1), `instant_area_include_origin` (C1), `instant_area_up` (C1), `known_area` (C1), `thunderwave_unsecured_objects` (C1) | – |
| longstrider | – | `material_component_available` (R2) | – | – |
| mage_armor | – | `all_targets_willing` (R3), `material_component_available` (R2), `target_willing` (R3) | – | – |
| mage_armour | – | `all_targets_willing` (R3), `material_component_available` (R2), `target_willing` (R3) | – | – |
| mage_hand | – | – | `utility_form_id` (C1), `utility_object_id` (C1), `utility_operation` (C1), `utility_output_id` (C1), `utility_point` (C1) | – |
| magic_missile | – | – | `attack_targets` (C2), `projectile_targets` (C2) | – |
| mass_cure_wounds | `caster_can_see_origin` (S1) | – | `environment_origin` (C1), `known_area` (C1) | – |
| mass_healing_word | `caster_can_see_origin` (S1) | – | – | – |
| mending | `created_actor_lighting` (S10), `illusion_lighting` (S10), `mansion_lighting` (S10), `minor_same_plane` (S7), `phantom_steed_lighting` (S10), `rope_trick_lighting` (S10) | `created_creature_type` (R4), `dream_messenger_willing` (R3), `mask_creature_type` (R4), `mask_willing` (R3), `material_component_available` (R2), `teleport_holder_willing` (R3) | `alarm_mode` (C1), `animated_actor_ids` (C1), `animated_bodies` (C1), `animated_bones` (C1), `animated_mode` (C1), `appearance_cube_min` (C1), `appearance_description` (C1), `appearance_position` (C1), `appearance_smell` (C1), `appearance_sound` (C1), `appearance_specs` (C1), `appearance_tactile_kind` (C1), `appearance_terrain_kind` (C1), `awaken_language` (C1), `awaken_plant_form` (C1), `awaken_subject` (C1), `barrier_exterior_color` (C1), `barrier_interior_light` (C1), `barrier_subject` (C1), `body_vessel_id` (C1), `circle_depiction_depth` (C1), `clone_age` (C1), `created_actor_position` (C1), `created_individual_id` (C1), `created_undead_actor_ids` (C1), `created_undead_bodies` (C1), `created_undead_form` (C1), `created_undead_mode` (C1), `demiplane_door_depth` (C1), `demiplane_door_height` (C1), `demiplane_door_width` (C1), `demiplane_face` (C1), `demiplane_material` (C1), `demiplane_room` (C1), `demiplane_surface_id` (C1), `demiplane_wall_thickness` (C1), `divination_connection_item_id` (C1), `divination_described_by_acquaintance` (C1), `divination_destination` (C1), `divination_event_tick` (C1), `divination_existing_knowledge` (C1), `divination_gm_answer` (C1), `divination_known_beyond_barrier` (C1), `divination_nature_facts` (C1), `divination_nature_setting` (C1), `divination_omen` (C1), `divination_recipient_description` (C1), `divination_scry_connection` (C1), `divination_scry_kind` (C1), `divination_scry_knowledge` (C1), `divination_subject` (C1), `divination_subject_familiar` (C1), `divination_subject_famous` (C1), `divination_subject_met` (C1), `divination_target_knows_caster` (C1), `divination_thought_mode` (C1), `divination_touch_uninterrupted` (C1), `divination_visited_location` (C1), `dream_environment` (C1), `dream_message_words` (C1), `dream_terrifying` (C1), `earthquake_fissure_axis` (C1), `earthquake_fissure_edges` (C1), `earthquake_fissure_offsets` (C1), `earthquake_fissures` (C1), `earthquake_point` (C1), `earthquake_structures` (C1), `environment_cylinder_face` (C1), `environment_element` (C1), `environment_fire_ring_diameter` (C1), `environment_fire_wall_length` (C1), `environment_fire_wall_shape` (C1), `environment_fire_wall_side` (C1), `environment_flood_rise` (C1), `environment_force_targets` (C1), `environment_ice_push_side` (C1), `environment_include_origin` (C1), `environment_origin` (C1), `environment_pack_id` (C1), `environment_redirect_direction` (C1), `environment_spirit_appearance` (C1), `environment_thorn_wall_length` (C1), `environment_thorn_wall_shape` (C1), `environment_trench_axis` (C1), `environment_trench_width` (C1), `environment_unaffected_targets` (C1), `environment_wall_axis` (C1), `environment_wall_length` (C1), `environment_water_effect` (C1), `environment_water_geometry_id` (C1), `environment_water_side` (C1), `environment_wave_direction` (C1), `environment_weather_direction` (C1), `environment_weather_precipitation_change` (C1), `environment_weather_temperature_change` (C1), `environment_weather_wind_change` (C1), `environment_web_anchor_ids` (C1), `environment_web_layer` (C1), `environment_whirlpool_top_diameter` (C1), `environment_wind_wall_height` (C1), `environment_wind_wall_length` (C1), `environment_wind_wall_thickness` (C1), `familiar_form_id` (C1), `force_id` (C1), `force_on_ground` (C1), `force_position` (C1), `gate_depiction_depth` (C1), `gate_destination_subject` (C1), `gate_diameter` (C1), `gate_front` (C1), `gate_id` (C1), `glyph_damage_type` (C1), `glyph_diameter` (C1), `gravity_grab_actors` (C1), `gravity_grab_objects` (C1), `gravity_origin` (C1), `guards_wards_corridors` (C1), `guards_wards_designations` (C1), `guards_wards_height` (C1), `guards_wards_lamps` (C1), `guards_wards_mouths` (C1), `guards_wards_origin` (C1), `guards_wards_other_effect` (C1), `guards_wards_password` (C1), `guards_wards_stairs` (C1), `gust_direction` (C1), `gust_height` (C1), `gust_include_origin` (C1), `hallow_effect_types` (C1), `hallow_extra` (C1), `hallow_origin` (C1), `hallow_radius` (C1), `hallow_ward_types` (C1), `heated_object_id` (C1), `illumination_color` (C1), `illumination_combined` (C1), `illumination_object` (C1), `illumination_points` (C1), `illumination_position` (C1), `illusion_description` (C1), `illusion_minor_mode` (C1), `illusion_opaque` (C1), `illusion_performance_seconds` (C1), `illusion_position` (C1), `illusion_size` (C1), `illusion_smell` (C1), `illusion_sound` (C1), `illusion_sound_volume` (C1), `illusion_subject_kind` (C1), `illusion_temperature` (C1), `illusion_trigger` (C1), `illusion_trigger_modality` (C1), `information_familiar` (C1), `information_kind` (C1), `information_obvious_place` (C1), `information_position` (C1), `information_seen_close` (C1), `information_sense` (C1), `information_subject` (C1), `insect_form` (C1), `known_area` (C1), `levitate_rise` (C1), `levitate_subject` (C1), `magic_zone_origin` (C1), `magic_zone_shape` (C1), `magic_zone_side` (C1), `mansion_banquet` (C1), `mansion_designated` (C1), `mansion_door_depth` (C1), `mansion_floor_cells` (C1), `mansion_furnishings` (C1), `mansion_id` (C1), `mansion_servants` (C1), `mansion_wall_thickness` (C1), `mask_chosen_creatures` (C1), `mask_end_after_rounds` (C1), `mask_end_description` (C1), `mask_object_aura` (C1), `mask_school` (C1), `mask_subject` (C1), `meld_stone_subject` (C1), `message_words` (C1), `minor_color` (C1), `minor_cube_face` (C1), `minor_description` (C1), `minor_earth_material` (C1), `minor_earth_mode` (C1), `minor_elementals_damage_type` (C1), `minor_form_id` (C1), `minor_mode` (C1), `minor_object_id` (C1), `minor_operation` (C1), `minor_output_id` (C1), `minor_point` (C1), `minor_retire_source_id` (C1), `minor_scent` (C1), `minor_water_mode` (C1), `mirage_corner` (C1), `mirage_description` (C1), `mirage_ground_mode` (C1), `mirage_side_feet` (C1), `mirage_smell` (C1), `mirage_sound` (C1), `mirage_structures` (C1), `mirage_tactile_kind` (C1), `mirage_terrain_changes` (C1), `mirage_terrain_kind` (C1), `mouth_delivery_seconds` (C1), `mouth_words` (C1), `object_break_id` (C1), `object_cells` (C1), `object_container_ids` (C1), `object_craft` (C1), `object_cube_face` (C1), `object_designated_creatures` (C1), `object_extent` (C1), `object_fabricate_layout` (C1), `object_form` (C1), `object_hinges` (C1), `object_latches` (C1), `object_materials` (C1), `object_mode` (C1), `object_output_id` (C1), `object_password` (C1), `object_point` (C1), `object_quantity` (C1), `object_shape` (C1), `object_target_id` (C1), `passwall_depth` (C1), `passwall_face` (C1), `passwall_height` (C1), `passwall_surface_id` (C1), `passwall_width` (C1), `path_location` (C1), `phantasm_damage_appearance` (C1), `phantasm_dangerous` (C1), `phantom_equipment_extents` (C1), `phantom_rider` (C1), `phantom_saddle_height` (C1), `phantom_steed_appearance` (C1), `phantom_steed_height` (C1), `phantom_steed_id` (C1), `phantom_steed_position` (C1), `planar_ally` (C1), `planar_ally_position` (C1), `planar_patron` (C1), `plant_growth_exclusions` (C1), `plant_growth_mode` (C1), `plant_growth_point` (C1), `prismatic_wall_axis` (C1), `prismatic_wall_designations` (C1), `prismatic_wall_height` (C1), `prismatic_wall_length` (C1), `prismatic_wall_origin` (C1), `project_image_location` (C1), `reaction_trigger_id` (C1), `requested_ally_name` (C1), `rope_trick_door_depth` (C1), `rope_trick_floor_cells` (C1), `rope_trick_id` (C1), `rope_trick_rope` (C1), `rope_trick_wall_thickness` (C1), `script_apparent` (C1), `script_handwriting` (C1), `script_language` (C1), `script_original` (C1), `script_readers` (C1), `script_surface` (C1), `secret_chest_ethereal_anchor` (C1), `secret_chest_id` (C1), `secret_chest_replica` (C1), `secure_area_floor_length` (C1), `secure_area_floor_width` (C1), `secure_area_origin` (C1), `secure_area_password` (C1), `secure_area_reverse` (C1), `secure_area_security` (C1), `secure_area_side` (C1), `secure_area_types` (C1), `simulacrum_friends` (C1), `simulacrum_pile` (C1), `solid_wall_axis` (C1), `solid_wall_origin` (C1), `supply_hand_form_id` (C1), `supply_output_id` (C1), `supply_point` (C1), `symbol_effect` (C1), `telekinesis_destination` (C1), `telekinesis_operation` (C1), `telekinesis_subject` (C1), `teleport_object_subject` (C1), `travel_companion_destination` (C1), `travel_destination` (C1), `travel_destination_subject` (C1), `travel_exploration_destinations` (C1), `travel_origin_subject` (C1), `travel_prepare_sanctuary` (C1), `trigger_anchor` (C1), `trigger_anchor_kind` (C1), `trigger_approach_feet` (C1), `trigger_creature_types` (C1), `trigger_description` (C1), `trigger_events` (C1), `trigger_extent` (C1), `trigger_password` (C1), `trigger_position` (C1), `tsunami_axis` (C1), `tsunami_height` (C1), `tsunami_length` (C1), `tsunami_origin` (C1), `tsunami_thickness` (C1), `utility_form_id` (C1), `utility_object_id` (C1), `utility_operation` (C1), `utility_output_id` (C1), `utility_point` (C1), `utility_sapphire_id` (C1), `ward_chosen` (C1), `wish_spell` (C1) | `fire_bolt_object_facts` (A3), `magic_jar_container` (A3), `mouth_repeat` (A3), `return_created_individual` (A3) |
| meteor_swarm | `witness_state_ids` (S3) | – | `ice_storm_ground_zone_ids` (C1) | – |
| misty_step | – | `all_targets_willing` (R3) | `travel_companion_destination` (C1), `travel_destination` (C1), `travel_exploration_destinations` (C1) | – |
| poison_spray | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C2), `minor_elementals_damage_type` (C1), `object_target_id` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| polymorph | – | `all_targets_willing` (R3), `material_component_available` (R2), `target_willing` (R3) | `transformation_appearance` (C1), `transformation_form` (C1), `transformation_forms` (C1) | `transformation_accept_temporary_hp` (A3), `transformation_equipment` (A3), `transformation_seen_before` (A3) |
| power_word_heal | – | – | `selected_restoration_condition` (C1) | – |
| power_word_kill | `witness_state_ids` (S3) | – | – | – |
| power_word_stun | – | – | – | – |
| protection_from_energy | – | `target_willing` (R3) | `selected_damage_type` (C1) | – |
| protection_from_evil_and_good | – | `all_targets_willing` (R3), `material_component_available` (R2), `target_willing` (R3) | – | – |
| ray_of_frost | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C2), `minor_elementals_damage_type` (C1), `object_target_id` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| ray_of_sickness | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| revivify | – | `material_component_available` (R2) | `recovery_choice` (C1), `recovery_effect` (C1), `recovery_item` (C1), `recovery_position` (C1), `recovery_source_id` (C1), `recovery_surface` (C1) | – |
| sacred_flame | `witness_state_ids` (S3) | – | `attack_targets` (C2), `object_target_id` (C1) | – |
| scorching_ray | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C2), `minor_elementals_damage_type` (C1) | – |
| shatter | `witness_state_ids` (S3) | `material_component_available` (R2) | `thunderwave_unsecured_objects` (C1) | – |
| shield | – | – | `reaction_trigger_id` (C1) | – |
| shield_of_faith | – | `material_component_available` (R2) | – | – |
| shillelagh | `all_targets_in_area` (S6) | `calm_allies` (R3), `material_component_available` (R2) | `calm_indifference_targets` (C2) | `actor_spell_weapon` (A3), `actor_spell_weapon_hand` (A3), `calm_indifferent_toward` (A3) |
| shocking_grasp | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C2), `minor_elementals_damage_type` (C1), `object_target_id` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| sleep | – | `fighting_caster_targets` (R3), `material_component_available` (R2), `sleepless_targets` (R4) | `environment_origin` (C1), `instant_area_apex` (C1), `instant_area_direction` (C1), `instant_area_include_origin` (C1), `known_area` (C1) | – |
| sleet_storm | – | `material_component_available` (R2) | `environment_cylinder_face` (C1), `environment_origin` (C1), `known_area` (C1) | – |
| spare_the_dying | – | – | – | – |
| speak_with_animals | – | – | `information_kind` (C1), `information_sense` (C1), `information_subject` (C1) | – |
| starry_wisp | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| stinking_cloud | – | `material_component_available` (R2) | `environment_origin` (C1), `known_area` (C1) | – |
| stoneskin | – | `material_component_available` (R2), `target_willing` (R3) | `selected_damage_type` (C1) | – |
| suggestion | – | `caster_allies` (R3), `material_component_available` (R2) | `activity_words` (C1), `command` (C1), `geas_command` (C1) | `activity_achievable` (A3), `activity_harmful` (A3) |
| summon_dragon | `created_actor_lighting` (S10) | `material_component_available` (R2) | `created_actor_height` (C1), `created_actor_position` (C1), `selected_damage_type` (C1), `summon_id` (C1) | – |
| sunburst | `caster_can_see_origin` (S1), `witness_state_ids` (S3) | `material_component_available` (R2) | `sunburst_origin` (C1), `sunburst_plane` (C1) | – |
| thaumaturgy | `minor_same_plane` (S7) | – | `minor_color` (C1), `minor_cube_face` (C1), `minor_description` (C1), `minor_earth_material` (C1), `minor_earth_mode` (C1), `minor_form_id` (C1), `minor_mode` (C1), `minor_object_id` (C1), `minor_operation` (C1), `minor_output_id` (C1), `minor_point` (C1), `minor_retire_source_id` (C1), `minor_scent` (C1), `minor_water_mode` (C1) | – |
| thunderwave | `witness_state_ids` (S3) | – | – | – |
| tree_stride | – | `all_targets_willing` (R3) | – | – |
| true_strike | – | `material_component_available` (R2) | `minor_elementals_damage_type` (C1), `true_strike_attack_mode` (C1), `true_strike_damage_choice` (C1), `true_strike_two_handed` (C1), `true_strike_weapon` (C1) | – |
| vicious_mockery | `witness_state_ids` (S3) | – | `attack_targets` (C2), `object_target_id` (C1) | – |
| vitriolic_sphere | `witness_state_ids` (S3) | `material_component_available` (R2) | `thunderwave_unsecured_objects` (C1) | – |
| wall_of_fire | – | `material_component_available` (R2) | `environment_fire_ring_diameter` (C1), `environment_fire_wall_length` (C1), `environment_fire_wall_shape` (C1), `environment_fire_wall_side` (C1), `environment_origin` (C1), `environment_wall_axis` (C1) | – |
| wall_of_stone | – | `material_component_available` (R2) | `solid_wall_axis` (C1), `solid_wall_origin` (C1) | – |
| web | – | `material_component_available` (R2) | `environment_origin` (C1), `environment_web_anchor_ids` (C1), `environment_web_layer` (C1), `known_area` (C1) | – |
| zone_of_truth | – | – | `dialogue_position` (C1), `known_area` (C1) | – |

## Reasons

| Id | Reason |
|---|---|
| A1 | Only circumstances Sylvia does not model; every saved source of Advantage, Disadvantage or a bonus is applied automatically. |
| A2 | Whether the party knows of this spell effect, so it is shown on the map: the GM decides what the players know. |
| A3 | A fact about the fiction that Sylvia does not model; the GM adjudicates it. |
| C1 | A game-level choice the caller makes (what, where, how, which option). |
| C2 | Who acts or who is targeted: the game-level choice. |
| C3 | Names the saved creature or object the call is about: a choice of who. |
| C4 | The creature chooses to fail or skip a save: a choice. |
| C5 | This tool exists to record or set this value: the GM supplies it. |
| R1 | Saved on the acting creature or the effect that caused it (stat block attack, mount, conditions, save DC); asked only when nothing is saved, such as a GM-adapted attack. |
| R2 | Equipment, hands and components are saved on the character or creature. |
| R3 | Willingness and sides are recorded relationships (party, allies, prepared hostility); asked only when nothing is recorded. |
| R4 | A creature statistic; saved on a character or prepared creature (supplied once when the GM prepares the creature). |
| S1 | Sight or hearing between saved bodies: line of sight, light, blindness, invisibility and obscurement are all saved. |
| S2 | A distance between two saved bodies or points; measured from the map. |
| S3 | Who can perceive the event, and terrain at a position, come from the map and saved senses. |
| S4 | Line of effect or a route through saved geometry; measured from the map. |
| S5 | Reach or touch between saved bodies; measured from the map. |
| S6 | Area membership, height and support come from saved geometry. |
| S7 | The plane each saved body is on is saved state. |
| S8 | Whether a space is free is saved state. |
| S9 | Cover from saved walls, objects and bodies; measured from the map. |
| S10 | Light and obscurement at a position come from saved lit zones and environments. |
