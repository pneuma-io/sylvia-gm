# Engine actions: input inventory

> **Generated** by `cargo xtask srd-lite inventory` from the input annotations in
> `rulesets/srd-lite/package-record.json`. Don't edit it by hand: change an annotation and
> run the command. `cargo xtask srd-lite check` fails when this file is stale.

Every input the Game Master can give each public SRD Lite 0.3.32 tool, and where its value comes
from ([Engine actions](engine-actions.md)).

## How to read it

- **Today:** `required` or `optional` for the GM.
- **After:**
  - **theatre of the mind only:** in a mapped scene, Sylvia measures it from the saved map. The GM
    gives it only when the scene has no map.
  - **derived when saved:** Sylvia reads it from saved state. The GM gives it only when nothing is
    saved.
  - **always (caller):** a game-level choice: who, what, where or which option.
  - **always (GM rules):** a fact about the fiction that Sylvia doesn't model.
- **Why:** a reason id from the table at the end.

Inputs the host fills are counted, not listed.

## Summary

188 public tools. Model-visible inputs, each spell's own inputs included:

| After | Inputs |
|---|---|
| theatre of the mind only | 238 |
| derived when saved | 16 |
| always (caller) | 2758 |
| always (GM rules) | 735 |

## Tools

### `ability_check`

| Input | Today | After | Why |
|---|---|---|---|
| `ability` | required | always (caller) | C1 |
| `actor` | required | always (caller) | C2 |
| `advantage` | optional | always (GM rules) | A3 |
| `circumstantial_modifier` | required | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `fear_source_in_sight` | optional | always (GM rules) | A3 |
| `finding_target` | optional | always (caller) | C2 |
| `interaction_target` | optional | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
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
| `actor_state` | required | always (caller) | C2 |
| `lasting_state` | optional | always (caller) | C2 |
| `set_name` | required | always (caller) | C1 |

### `admit_srd_native_wight_rise_language`

| Input | Today | After | Why |
|---|---|---|---|
| `corpse_state` | required | always (caller) | C2 |
| `other_language` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `advance_combat_encounter_turn`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `lasting_state` | optional | always (caller) | C2 |
| `witness_state_ids` | optional | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `advance_group_combat_encounter_turn`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `witness_state_ids` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `advance_srd_lasting_time`

| Input | Today | After | Why |
|---|---|---|---|
| `elapsed_rounds` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `witness_state_ids` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `advance_stable_recovery`

| Input | Today | After | Why |
|---|---|---|---|
| `elapsed_hours` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `target` | required | always (caller) | C2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

### `ask_srd_divination_question`

| Input | Today | After | Why |
|---|---|---|---|
| `answer_is_correct` | optional | always (GM rules) | A3 |
| `answer_reason` | optional | always (GM rules) | A3 |
| `answer_words` | required | always (caller) | C1 |
| `caster_state` | required | always (caller) | C2 |
| `question` | required | always (caller) | C1 |
| `spell` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `attack_srd_altered_natural_weapon`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `actor_state` | required | always (caller) | C2 |
| `advantage` | optional | always (GM rules) | A3 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `fear_source_in_sight` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_is_charmer` | required | derived when saved | R3 |
| `target_state` | required | always (caller) | C2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `attack_srd_transformed_form`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `actor_state` | required | always (caller) | C2 |
| `advantage` | optional | always (GM rules) | A3 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `attack_name` | required | always (caller) | C1 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `fear_source_in_sight` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_is_charmer` | required | derived when saved | R3 |
| `target_state` | required | always (caller) | C2 |
| `use_multiattack` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `award_srd_advancement`

| Input | Today | After | Why |
|---|---|---|---|
| `award_id` | required | always (caller) | C1 |
| `character` | required | always (caller) | C2 |
| `character_state` | required | always (caller) | C2 |
| `evidence` | required | always (caller) | C1 |
| `xp` | required | always (caller) | C1 |

### `begin_combat_turn`

| Input | Today | After | Why |
|---|---|---|---|
| `environment_incendiary_direction` | optional | always (caller) | C1 |
| `hound_bite_choices` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `witness_state_ids` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `begin_srd_after_hit_smite`

| Input | Today | After | Why |
|---|---|---|---|
| `activity_achievable` | optional | always (GM rules) | A3 |
| `activity_harmful` | optional | always (GM rules) | A3 |
| `activity_words` | optional | always (caller) | C1 |
| `actor_spell_choice` | optional | always (caller) | C1 |
| `actor_spell_weapon` | optional | always (GM rules) | A3 |
| `actor_spell_weapon_hand` | optional | always (GM rules) | A3 |
| `advantage` | optional | always (GM rules) | A3 |
| `affinity_kind` | optional | always (caller) | C1 |
| `affinity_mode` | optional | always (caller) | C1 |
| `alarm_mode` | optional | always (caller) | C1 |
| `all_attack_targets_have_clear_path` | optional | theatre of the mind only | S4 |
| `all_targets_have_clear_path` | optional | theatre of the mind only | S4 |
| `all_targets_in_area` | optional | always (GM rules) | A3 |
| `all_targets_willing` | optional | always (caller) | C1 |
| `animated_actor_ids` | optional | always (caller) | C1 |
| `animated_bodies` | optional | always (caller) | C1 |
| `animated_bones` | optional | always (caller) | C1 |
| `animated_mode` | optional | always (caller) | C1 |
| `animated_object_ids` | optional | always (caller) | C1 |
| `appearance_cube_min` | optional | always (caller) | C1 |
| `appearance_description` | optional | always (caller) | C1 |
| `appearance_position` | optional | always (caller) | C1 |
| `appearance_smell` | optional | always (caller) | C1 |
| `appearance_sound` | optional | always (caller) | C1 |
| `appearance_specs` | optional | always (caller) | C1 |
| `appearance_tactile_kind` | optional | always (caller) | C1 |
| `appearance_terrain_kind` | optional | always (caller) | C1 |
| `area_object_targets` | optional | always (caller) | C1 |
| `astral_anchor` | optional | always (caller) | C1 |
| `astral_companions` | optional | always (caller) | C1 |
| `attack_targets` | optional | always (caller) | C1 |
| `attack_targets_unable_to_see_caster` | optional | theatre of the mind only | S1 |
| `attack_targets_within_5_feet` | optional | theatre of the mind only | S5 |
| `awaken_language` | optional | always (caller) | C1 |
| `awaken_plant_form` | optional | always (caller) | C1 |
| `awaken_subject` | optional | always (caller) | C1 |
| `barrier_exterior_color` | optional | always (caller) | C1 |
| `barrier_interior_light` | optional | always (caller) | C1 |
| `barrier_subject` | optional | always (caller) | C1 |
| `blinded_targets` | optional | always (caller) | C1 |
| `body_vessel_id` | optional | always (caller) | C1 |
| `calm_allies` | optional | always (GM rules) | A3 |
| `calm_indifference_targets` | optional | always (caller) | C1 |
| `calm_indifferent_toward` | optional | always (GM rules) | A3 |
| `caster` | optional | always (caller) | C2 |
| `caster_allies` | optional | always (GM rules) | A3 |
| `caster_can_hear_target` | optional | theatre of the mind only | S1 |
| `caster_can_see_all_targets` | optional | theatre of the mind only | S1 |
| `caster_can_see_origin` | optional | always (GM rules) | A3 |
| `caster_can_see_summon_space` | optional | always (GM rules) | A3 |
| `caster_can_see_target` | optional | theatre of the mind only | S1 |
| `caster_can_touch_all_targets` | optional | theatre of the mind only | S5 |
| `caster_can_touch_target` | optional | theatre of the mind only | S5 |
| `caster_state` | required | always (caller) | C2 |
| `caster_unseen_attack_targets` | optional | theatre of the mind only | S1 |
| `casting_mode` | optional | always (caller) | C1 |
| `celestial_healing_targets` | optional | always (caller) | C1 |
| `celestial_origin_face` | optional | always (caller) | C1 |
| `celestial_searing_targets` | optional | always (caller) | C1 |
| `charisma_targets` | optional | always (caller) | C1 |
| `chosen_ability` | optional | always (caller) | C1 |
| `circle_depiction_depth` | optional | always (caller) | C1 |
| `clone_age` | optional | always (caller) | C1 |
| `close_enemy_can_see_caster` | optional | always (GM rules) | A3 |
| `close_enemy_incapacitated` | optional | always (GM rules) | A3 |
| `command` | optional | always (caller) | C1 |
| `conjured_point` | optional | always (caller) | C1 |
| `conjured_source_id` | optional | always (caller) | C1 |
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
| `cover` | optional | theatre of the mind only | S9 |
| `created_actor_height` | optional | always (caller) | C1 |
| `created_actor_lighting` | optional | always (GM rules) | A3 |
| `created_actor_position` | optional | always (caller) | C1 |
| `created_creature_type` | optional | always (caller) | C1 |
| `created_individual_id` | optional | always (caller) | C1 |
| `created_undead_actor_ids` | optional | always (caller) | C1 |
| `created_undead_bodies` | optional | always (caller) | C1 |
| `created_undead_form` | optional | always (caller) | C1 |
| `created_undead_mode` | optional | always (caller) | C1 |
| `curse_ability` | optional | always (caller) | C1 |
| `curse_mode` | optional | always (caller) | C1 |
| `deafened_targets` | optional | always (caller) | C1 |
| `delayed_blast_origin` | optional | always (caller) | C1 |
| `demiplane_door_depth` | optional | always (caller) | C1 |
| `demiplane_door_height` | optional | always (caller) | C1 |
| `demiplane_door_width` | optional | always (caller) | C1 |
| `demiplane_face` | optional | always (caller) | C1 |
| `demiplane_material` | optional | always (caller) | C1 |
| `demiplane_room` | optional | always (caller) | C1 |
| `demiplane_surface_id` | optional | always (caller) | C1 |
| `demiplane_wall_thickness` | optional | always (caller) | C1 |
| `dexterity_targets` | optional | always (caller) | C1 |
| `dialogue_position` | optional | always (caller) | C1 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `disintegrate_source_id` | optional | always (caller) | C1 |
| `disintegrate_source_kind` | optional | always (caller) | C1 |
| `divination_connection_item_id` | optional | always (caller) | C1 |
| `divination_described_by_acquaintance` | optional | always (caller) | C1 |
| `divination_destination` | optional | always (caller) | C1 |
| `divination_event_tick` | optional | always (caller) | C1 |
| `divination_existing_knowledge` | optional | always (caller) | C1 |
| `divination_gm_answer` | optional | always (caller) | C1 |
| `divination_known_beyond_barrier` | optional | always (caller) | C1 |
| `divination_nature_facts` | optional | always (caller) | C1 |
| `divination_nature_setting` | optional | always (caller) | C1 |
| `divination_omen` | optional | always (caller) | C1 |
| `divination_recipient_description` | optional | always (caller) | C1 |
| `divination_scry_connection` | optional | always (caller) | C1 |
| `divination_scry_kind` | optional | always (caller) | C1 |
| `divination_scry_knowledge` | optional | always (caller) | C1 |
| `divination_subject` | optional | always (caller) | C1 |
| `divination_subject_familiar` | optional | always (caller) | C1 |
| `divination_subject_famous` | optional | always (caller) | C1 |
| `divination_subject_met` | optional | always (caller) | C1 |
| `divination_target_knows_caster` | optional | always (caller) | C1 |
| `divination_thought_mode` | optional | always (caller) | C1 |
| `divination_touch_uninterrupted` | optional | always (caller) | C1 |
| `divination_visited_location` | optional | always (caller) | C1 |
| `dream_environment` | optional | always (caller) | C1 |
| `dream_message_words` | optional | always (caller) | C1 |
| `dream_messenger` | optional | always (caller) | C2 |
| `dream_messenger_willing` | optional | always (caller) | C1 |
| `dream_terrifying` | optional | always (caller) | C1 |
| `earth_elevation_change` | optional | always (caller) | C1 |
| `earth_geometry_id` | optional | always (caller) | C1 |
| `earthquake_fissure_axis` | optional | always (caller) | C1 |
| `earthquake_fissure_edges` | optional | always (caller) | C1 |
| `earthquake_fissure_offsets` | optional | always (caller) | C1 |
| `earthquake_fissures` | optional | always (caller) | C1 |
| `earthquake_point` | optional | always (caller) | C1 |
| `earthquake_structures` | optional | always (caller) | C1 |
| `enemy_within_5_feet` | optional | always (GM rules) | A3 |
| `environment_cylinder_face` | optional | always (caller) | C1 |
| `environment_element` | optional | always (caller) | C1 |
| `environment_fire_ring_diameter` | optional | always (caller) | C1 |
| `environment_fire_wall_length` | optional | always (caller) | C1 |
| `environment_fire_wall_shape` | optional | always (caller) | C1 |
| `environment_fire_wall_side` | optional | always (caller) | C1 |
| `environment_flood_rise` | optional | always (caller) | C1 |
| `environment_force_targets` | optional | always (caller) | C1 |
| `environment_ice_push_side` | optional | always (caller) | C1 |
| `environment_include_origin` | optional | always (caller) | C1 |
| `environment_lightning_point` | optional | always (caller) | C1 |
| `environment_origin` | optional | always (caller) | C1 |
| `environment_pack_height` | optional | always (caller) | C1 |
| `environment_pack_id` | optional | always (caller) | C1 |
| `environment_redirect_direction` | optional | always (caller) | C1 |
| `environment_spirit_appearance` | optional | always (caller) | C1 |
| `environment_thorn_wall_length` | optional | always (caller) | C1 |
| `environment_thorn_wall_shape` | optional | always (caller) | C1 |
| `environment_trench_axis` | optional | always (caller) | C1 |
| `environment_trench_width` | optional | always (caller) | C1 |
| `environment_unaffected_targets` | optional | always (caller) | C1 |
| `environment_wall_axis` | optional | always (caller) | C1 |
| `environment_wall_length` | optional | always (caller) | C1 |
| `environment_water_effect` | optional | always (caller) | C1 |
| `environment_water_geometry_id` | optional | always (caller) | C1 |
| `environment_water_side` | optional | always (caller) | C1 |
| `environment_wave_direction` | optional | always (caller) | C1 |
| `environment_weather_direction` | optional | always (caller) | C1 |
| `environment_weather_precipitation_change` | optional | always (caller) | C1 |
| `environment_weather_temperature_change` | optional | always (caller) | C1 |
| `environment_weather_wind_change` | optional | always (caller) | C1 |
| `environment_whirlpool_top_diameter` | optional | always (caller) | C1 |
| `environment_wind_wall_height` | optional | always (caller) | C1 |
| `environment_wind_wall_length` | optional | always (caller) | C1 |
| `environment_wind_wall_thickness` | optional | always (caller) | C1 |
| `eyebite_mode` | optional | always (caller) | C1 |
| `familiar_form_id` | optional | always (caller) | C1 |
| `fey_appearance` | optional | always (caller) | C1 |
| `fey_attack_target` | optional | always (caller) | C1 |
| `fey_height` | optional | always (caller) | C1 |
| `fighting_caster_targets` | optional | always (GM rules) | A3 |
| `fire_bolt_object_facts` | optional | always (GM rules) | A3 |
| `fire_storm_cubes` | optional | always (caller) | C1 |
| `flame_blade_hand` | optional | always (caller) | C1 |
| `force_id` | optional | always (caller) | C1 |
| `force_on_ground` | optional | always (caller) | C1 |
| `force_position` | optional | always (caller) | C1 |
| `force_target` | optional | always (caller) | C2 |
| `forego_save_targets` | optional | always (caller) | C1 |
| `freezing_globe_point` | optional | always (caller) | C1 |
| `freezing_sphere_hold` | optional | always (caller) | C1 |
| `freezing_surface_swimmers` | optional | always (caller) | C1 |
| `freezing_water` | optional | always (caller) | C1 |
| `gate_depiction_depth` | optional | always (caller) | C1 |
| `gate_destination_subject` | optional | always (caller) | C1 |
| `gate_diameter` | optional | always (caller) | C1 |
| `gate_front` | optional | always (caller) | C1 |
| `gate_id` | optional | always (caller) | C1 |
| `geas_command` | optional | always (caller) | C1 |
| `geas_suicidal` | optional | always (GM rules) | A3 |
| `glyph_damage_type` | optional | always (caller) | C1 |
| `glyph_diameter` | optional | always (caller) | C1 |
| `gravity_grab_actors` | optional | always (caller) | C1 |
| `gravity_grab_objects` | optional | always (caller) | C1 |
| `gravity_origin` | optional | always (caller) | C1 |
| `guards_wards_corridors` | optional | always (caller) | C1 |
| `guards_wards_designations` | optional | always (caller) | C1 |
| `guards_wards_height` | optional | always (caller) | C1 |
| `guards_wards_lamps` | optional | always (caller) | C1 |
| `guards_wards_mouths` | optional | always (caller) | C1 |
| `guards_wards_origin` | optional | always (caller) | C1 |
| `guards_wards_other_effect` | optional | always (caller) | C1 |
| `guards_wards_password` | optional | always (caller) | C1 |
| `guards_wards_stairs` | optional | always (caller) | C1 |
| `gust_direction` | optional | always (caller) | C1 |
| `gust_height` | optional | always (caller) | C1 |
| `gust_include_origin` | optional | always (caller) | C1 |
| `half_cover_targets` | optional | theatre of the mind only | S9 |
| `hallow_effect_types` | optional | always (caller) | C1 |
| `hallow_extra` | optional | always (caller) | C1 |
| `hallow_origin` | optional | always (caller) | C1 |
| `hallow_radius` | optional | always (caller) | C1 |
| `hallow_ward_types` | optional | always (caller) | C1 |
| `hand_crush` | optional | always (caller) | C1 |
| `hand_destination` | optional | always (caller) | C1 |
| `hand_height` | optional | always (caller) | C1 |
| `hand_id` | optional | always (caller) | C1 |
| `hand_option` | optional | always (caller) | C1 |
| `hand_position` | optional | always (caller) | C1 |
| `hand_push_feet` | optional | always (caller) | C1 |
| `hand_target` | optional | always (caller) | C2 |
| `healing_allocations` | optional | always (caller) | C1 |
| `heated_object_id` | optional | always (caller) | C1 |
| `hound_lighting` | optional | always (GM rules) | A3 |
| `hound_password` | optional | always (caller) | C1 |
| `ice_storm_ground_zone_ids` | optional | always (caller) | C1 |
| `illumination_color` | optional | always (caller) | C1 |
| `illumination_combined` | optional | always (caller) | C1 |
| `illumination_object` | optional | always (caller) | C1 |
| `illumination_points` | optional | always (caller) | C1 |
| `illumination_position` | optional | always (caller) | C1 |
| `illusion_description` | optional | always (caller) | C1 |
| `illusion_lighting` | optional | always (GM rules) | A3 |
| `illusion_minor_mode` | optional | always (caller) | C1 |
| `illusion_opaque` | optional | always (caller) | C1 |
| `illusion_performance_seconds` | optional | always (caller) | C1 |
| `illusion_position` | optional | always (caller) | C1 |
| `illusion_size` | optional | always (caller) | C1 |
| `illusion_smell` | optional | always (caller) | C1 |
| `illusion_sound` | optional | always (caller) | C1 |
| `illusion_sound_volume` | optional | always (caller) | C1 |
| `illusion_subject_kind` | optional | always (caller) | C1 |
| `illusion_temperature` | optional | always (caller) | C1 |
| `illusion_trigger` | optional | always (caller) | C1 |
| `illusion_trigger_modality` | optional | always (caller) | C1 |
| `imprisonment_component_id` | optional | always (caller) | C1 |
| `imprisonment_demiplane` | optional | always (caller) | C1 |
| `imprisonment_mode` | optional | always (caller) | C1 |
| `imprisonment_trigger` | optional | always (caller) | C1 |
| `imprisonment_trigger_likely_decade` | optional | always (caller) | C1 |
| `imprisonment_trigger_observable` | optional | always (caller) | C1 |
| `information_familiar` | optional | always (caller) | C1 |
| `information_kind` | optional | always (caller) | C1 |
| `information_lighting` | optional | always (GM rules) | A3 |
| `information_obvious_place` | optional | always (caller) | C1 |
| `information_position` | optional | always (caller) | C1 |
| `information_seen_close` | optional | always (caller) | C1 |
| `information_sense` | optional | always (caller) | C1 |
| `information_subject` | optional | always (caller) | C1 |
| `insect_form` | optional | always (caller) | C1 |
| `intelligence_targets` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `levitate_rise` | optional | always (caller) | C1 |
| `levitate_subject` | optional | always (caller) | C1 |
| `magic_jar_container` | optional | always (GM rules) | A3 |
| `magic_zone_origin` | optional | always (caller) | C1 |
| `magic_zone_shape` | optional | always (caller) | C1 |
| `magic_zone_side` | optional | always (caller) | C1 |
| `mansion_banquet` | optional | always (caller) | C1 |
| `mansion_designated` | optional | always (caller) | C1 |
| `mansion_door_depth` | optional | always (caller) | C1 |
| `mansion_floor_cells` | optional | always (caller) | C1 |
| `mansion_furnishings` | optional | always (caller) | C1 |
| `mansion_id` | optional | always (caller) | C1 |
| `mansion_lighting` | optional | always (GM rules) | A3 |
| `mansion_servants` | optional | always (caller) | C1 |
| `mansion_wall_thickness` | optional | always (caller) | C1 |
| `mask_chosen_creatures` | optional | always (caller) | C1 |
| `mask_creature_type` | optional | always (caller) | C1 |
| `mask_end_after_rounds` | optional | always (caller) | C1 |
| `mask_end_description` | optional | always (caller) | C1 |
| `mask_object_aura` | optional | always (caller) | C1 |
| `mask_school` | optional | always (caller) | C1 |
| `mask_subject` | optional | always (caller) | C1 |
| `mask_willing` | optional | always (caller) | C1 |
| `material_component_available` | optional | always (GM rules) | A3 |
| `material_item_ids` | optional | always (caller) | C1 |
| `meld_stone_subject` | optional | always (caller) | C1 |
| `memory_event_id` | optional | always (caller) | C1 |
| `memory_mode` | optional | always (caller) | C1 |
| `message_words` | optional | always (caller) | C1 |
| `minor_color` | optional | always (caller) | C1 |
| `minor_cube_face` | optional | always (caller) | C1 |
| `minor_description` | optional | always (caller) | C1 |
| `minor_earth_material` | optional | always (caller) | C1 |
| `minor_earth_mode` | optional | always (caller) | C1 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `minor_form_id` | optional | always (caller) | C1 |
| `minor_mode` | optional | always (caller) | C1 |
| `minor_object_id` | optional | always (caller) | C1 |
| `minor_operation` | optional | always (caller) | C1 |
| `minor_output_id` | optional | always (caller) | C1 |
| `minor_point` | optional | always (caller) | C1 |
| `minor_retire_source_id` | optional | always (caller) | C1 |
| `minor_same_plane` | optional | always (GM rules) | A3 |
| `minor_scent` | optional | always (caller) | C1 |
| `minor_water_mode` | optional | always (caller) | C1 |
| `mirage_corner` | optional | always (caller) | C1 |
| `mirage_description` | optional | always (caller) | C1 |
| `mirage_ground_mode` | optional | always (caller) | C1 |
| `mirage_side_feet` | optional | always (caller) | C1 |
| `mirage_smell` | optional | always (caller) | C1 |
| `mirage_sound` | optional | always (caller) | C1 |
| `mirage_structures` | optional | always (caller) | C1 |
| `mirage_tactile_kind` | optional | always (caller) | C1 |
| `mirage_terrain_changes` | optional | always (caller) | C1 |
| `mirage_terrain_kind` | optional | always (caller) | C1 |
| `mouth_delivery_seconds` | optional | always (caller) | C1 |
| `mouth_repeat` | optional | always (GM rules) | A3 |
| `mouth_words` | optional | always (caller) | C1 |
| `object_break_id` | optional | always (caller) | C1 |
| `object_cells` | optional | always (caller) | C1 |
| `object_component_ids` | optional | always (caller) | C1 |
| `object_container_ids` | optional | always (caller) | C1 |
| `object_craft` | optional | always (caller) | C1 |
| `object_cube_face` | optional | always (caller) | C1 |
| `object_designated_creatures` | optional | always (caller) | C1 |
| `object_extent` | optional | always (caller) | C1 |
| `object_fabricate_layout` | optional | always (caller) | C1 |
| `object_form` | optional | always (caller) | C1 |
| `object_hinges` | optional | always (caller) | C1 |
| `object_latches` | optional | always (caller) | C1 |
| `object_materials` | optional | always (caller) | C1 |
| `object_mode` | optional | always (caller) | C1 |
| `object_output_id` | optional | always (caller) | C1 |
| `object_password` | optional | always (caller) | C1 |
| `object_point` | optional | always (caller) | C1 |
| `object_quantity` | optional | always (caller) | C1 |
| `object_shape` | optional | always (caller) | C1 |
| `object_target_id` | optional | always (caller) | C1 |
| `origin_distance` | optional | always (GM rules) | A3 |
| `origin_has_clear_path` | optional | always (GM rules) | A3 |
| `passwall_depth` | optional | always (caller) | C1 |
| `passwall_face` | optional | always (caller) | C1 |
| `passwall_height` | optional | always (caller) | C1 |
| `passwall_surface_id` | optional | always (caller) | C1 |
| `passwall_width` | optional | always (caller) | C1 |
| `path_location` | optional | always (caller) | C1 |
| `phantasm_damage_appearance` | optional | always (caller) | C1 |
| `phantasm_dangerous` | optional | always (caller) | C1 |
| `phantom_equipment_extents` | optional | always (caller) | C1 |
| `phantom_rider` | optional | always (caller) | C1 |
| `phantom_saddle_height` | optional | always (caller) | C1 |
| `phantom_steed_appearance` | optional | always (caller) | C1 |
| `phantom_steed_height` | optional | always (caller) | C1 |
| `phantom_steed_id` | optional | always (caller) | C1 |
| `phantom_steed_lighting` | optional | always (GM rules) | A3 |
| `phantom_steed_position` | optional | always (caller) | C1 |
| `planar_ally` | optional | always (caller) | C1 |
| `planar_ally_position` | optional | always (caller) | C1 |
| `planar_patron` | optional | always (caller) | C1 |
| `plant_growth_exclusions` | optional | always (caller) | C1 |
| `plant_growth_mode` | optional | always (caller) | C1 |
| `plant_growth_point` | optional | always (caller) | C1 |
| `prismatic_apex` | optional | always (caller) | C1 |
| `prismatic_direction` | optional | always (caller) | C1 |
| `prismatic_include_origin` | optional | always (caller) | C1 |
| `prismatic_wall_axis` | optional | always (caller) | C1 |
| `prismatic_wall_designations` | optional | always (caller) | C1 |
| `prismatic_wall_height` | optional | always (caller) | C1 |
| `prismatic_wall_length` | optional | always (caller) | C1 |
| `prismatic_wall_origin` | optional | always (caller) | C1 |
| `project_image_location` | optional | always (caller) | C1 |
| `projectile_targets` | optional | always (caller) | C1 |
| `reaction_trigger_id` | optional | always (caller) | C1 |
| `recovery_choice` | optional | always (caller) | C1 |
| `recovery_effect` | optional | always (caller) | C1 |
| `recovery_item` | optional | always (caller) | C1 |
| `recovery_position` | optional | always (caller) | C1 |
| `recovery_source_id` | optional | always (caller) | C1 |
| `recovery_spoken_name` | optional | always (caller) | C1 |
| `recovery_surface` | optional | always (caller) | C1 |
| `requested_ally_name` | optional | always (caller) | C1 |
| `return_created_individual` | optional | always (GM rules) | A3 |
| `rider_ability` | optional | always (GM rules) | A3 |
| `rider_pending_action_id` | optional | always (caller) | C1 |
| `rope_trick_door_depth` | optional | always (caller) | C1 |
| `rope_trick_floor_cells` | optional | always (caller) | C1 |
| `rope_trick_id` | optional | always (caller) | C1 |
| `rope_trick_lighting` | optional | always (GM rules) | A3 |
| `rope_trick_rope` | optional | always (caller) | C1 |
| `rope_trick_wall_thickness` | optional | always (caller) | C1 |
| `script_apparent` | optional | always (caller) | C1 |
| `script_handwriting` | optional | always (caller) | C1 |
| `script_language` | optional | always (caller) | C1 |
| `script_original` | optional | always (caller) | C1 |
| `script_readers` | optional | always (caller) | C1 |
| `script_surface` | optional | always (caller) | C1 |
| `secret_chest_ethereal_anchor` | optional | always (caller) | C1 |
| `secret_chest_id` | optional | always (caller) | C1 |
| `secret_chest_replica` | optional | always (caller) | C1 |
| `secure_area_floor_length` | optional | always (caller) | C1 |
| `secure_area_floor_width` | optional | always (caller) | C1 |
| `secure_area_origin` | optional | always (caller) | C1 |
| `secure_area_password` | optional | always (caller) | C1 |
| `secure_area_reverse` | optional | always (caller) | C1 |
| `secure_area_security` | optional | always (caller) | C1 |
| `secure_area_side` | optional | always (caller) | C1 |
| `secure_area_types` | optional | always (caller) | C1 |
| `selected_damage_type` | optional | always (caller) | C1 |
| `selected_restoration_condition` | optional | always (caller) | C1 |
| `selected_skill` | optional | always (caller) | C1 |
| `shatter_object_targets` | optional | always (caller) | C1 |
| `simulacrum_friends` | optional | always (caller) | C1 |
| `simulacrum_pile` | optional | always (caller) | C1 |
| `sleepless_targets` | optional | always (GM rules) | A3 |
| `slot_resource` | optional | always (caller) | C1 |
| `solid_wall_axis` | optional | always (caller) | C1 |
| `solid_wall_origin` | optional | always (caller) | C1 |
| `somatic_component_available` | optional | always (GM rules) | A3 |
| `sorcerous_burst_extra_dice` | optional | always (caller) | C1 |
| `sorcerous_burst_extra_dice_limit` | optional | always (caller) | C1 |
| `spell` | required | always (caller) | C1 |
| `spell_grant` | optional | always (caller) | C1 |
| `spellbook_readable` | optional | always (GM rules) | A3 |
| `storm_cloud_point` | optional | always (caller) | C1 |
| `strength_targets` | optional | always (caller) | C1 |
| `summon_distance` | optional | always (GM rules) | A3 |
| `summon_id` | optional | always (caller) | C1 |
| `summon_space_unoccupied` | optional | always (GM rules) | A3 |
| `sunbeam_apex` | optional | always (caller) | C1 |
| `sunbeam_direction` | optional | always (caller) | C1 |
| `sunbeam_height` | optional | always (caller) | C1 |
| `sunbeam_mote_position` | optional | always (caller) | C1 |
| `sunburst_origin` | optional | always (caller) | C1 |
| `sunburst_plane` | optional | always (caller) | C1 |
| `supply_hand_form_id` | optional | always (caller) | C1 |
| `supply_output_id` | optional | always (caller) | C1 |
| `supply_point` | optional | always (caller) | C1 |
| `symbol_effect` | optional | always (caller) | C1 |
| `target` | optional | always (caller) | C2 |
| `target_can_see_caster` | optional | theatre of the mind only | S1 |
| `target_character` | optional | always (caller) | C2 |
| `target_distance` | optional | theatre of the mind only | S2 |
| `target_willing` | optional | always (caller) | C1 |
| `targets` | optional | always (caller) | C1 |
| `targets_max_distance` | optional | theatre of the mind only | S2 |
| `telekinesis_destination` | optional | always (caller) | C1 |
| `telekinesis_operation` | optional | always (caller) | C1 |
| `telekinesis_subject` | optional | always (caller) | C1 |
| `teleport_holder_willing` | optional | always (caller) | C1 |
| `teleport_object_subject` | optional | always (caller) | C1 |
| `three_quarters_cover_targets` | optional | theatre of the mind only | S9 |
| `thunderwave_unsecured_objects` | optional | always (caller) | C1 |
| `transformation_accept_temporary_hp` | optional | always (GM rules) | A3 |
| `transformation_appearance` | optional | always (caller) | C1 |
| `transformation_equipment` | optional | always (GM rules) | A3 |
| `transformation_form` | optional | always (caller) | C1 |
| `transformation_forms` | optional | always (caller) | C1 |
| `transformation_option` | optional | always (caller) | C1 |
| `transformation_same_basic_shape` | optional | always (caller) | C1 |
| `transformation_same_size` | optional | always (GM rules) | A3 |
| `transformation_seen_before` | optional | always (GM rules) | A3 |
| `travel_companion_destination` | optional | always (caller) | C1 |
| `travel_destination` | optional | always (caller) | C1 |
| `travel_destination_subject` | optional | always (caller) | C1 |
| `travel_exploration_destinations` | optional | always (caller) | C1 |
| `travel_origin_subject` | optional | always (caller) | C1 |
| `travel_prepare_sanctuary` | optional | always (caller) | C1 |
| `trigger_anchor` | optional | always (caller) | C1 |
| `trigger_anchor_kind` | optional | always (caller) | C1 |
| `trigger_approach_feet` | optional | always (caller) | C1 |
| `trigger_creature_types` | optional | always (caller) | C1 |
| `trigger_description` | optional | always (caller) | C1 |
| `trigger_events` | optional | always (caller) | C1 |
| `trigger_exempt_creatures` | optional | always (caller) | C1 |
| `trigger_extent` | optional | always (caller) | C1 |
| `trigger_password` | optional | always (caller) | C1 |
| `trigger_position` | optional | always (caller) | C1 |
| `true_polymorph_body` | optional | always (caller) | C1 |
| `true_polymorph_description` | optional | always (caller) | C1 |
| `true_polymorph_durability` | optional | always (caller) | C1 |
| `true_polymorph_material` | optional | always (caller) | C1 |
| `true_polymorph_mode` | optional | always (caller) | C1 |
| `true_polymorph_object` | optional | always (caller) | C2 |
| `true_polymorph_size` | optional | always (caller) | C1 |
| `true_strike_attack_mode` | optional | always (caller) | C1 |
| `true_strike_damage_choice` | optional | always (caller) | C1 |
| `true_strike_two_handed` | optional | always (caller) | C1 |
| `true_strike_weapon` | optional | always (caller) | C1 |
| `tsunami_axis` | optional | always (caller) | C1 |
| `tsunami_height` | optional | always (caller) | C1 |
| `tsunami_length` | optional | always (caller) | C1 |
| `tsunami_origin` | optional | always (caller) | C1 |
| `tsunami_thickness` | optional | always (caller) | C1 |
| `utility_form_id` | optional | always (caller) | C1 |
| `utility_object_id` | optional | always (caller) | C1 |
| `utility_operation` | optional | always (caller) | C1 |
| `utility_output_id` | optional | always (caller) | C1 |
| `utility_point` | optional | always (caller) | C1 |
| `utility_sapphire_id` | optional | always (caller) | C1 |
| `verbal_component_available` | optional | always (GM rules) | A3 |
| `ward_chosen` | optional | always (caller) | C1 |
| `wisdom_targets` | optional | always (caller) | C1 |
| `wish_spell` | optional | always (caller) | C1 |
| `wish_target` | optional | always (caller) | C2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

3 more filled by the host and never shown to the model.

### `begin_srd_character_attack`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `advantage` | required | always (GM rules) | A3 |
| `attack_ability` | required | always (GM rules) | A3 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `attack_mode` | required | always (caller) | C1 |
| `attack_sequence` | required | always (GM rules) | A3 |
| `circumstantial_modifier` | required | always (GM rules) | A3 |
| `disadvantage` | required | always (GM rules) | A3 |
| `fear_source_in_sight` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `mounted` | required | derived when saved | R1 |
| `other_wielded_weapons` | optional | always (GM rules) | A3 |
| `request_after_hit_smite` | optional | always (caller) | C1 |
| `shillelagh_damage_type` | optional | always (caller) | C1 |
| `stunning_forego_save` | optional | always (caller) | C1 |
| `target` | required | always (caller) | C2 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_is_charmer` | required | derived when saved | R3 |
| `use_graze_on_miss` | required | always (caller) | C1 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `use_shillelagh_ability` | optional | always (caller) | C1 |
| `use_stunning_strike` | optional | always (caller) | C1 |
| `weapon` | optional | always (caller) | C1 |
| `weapon_hand` | optional | always (caller) | C1 |
| `wielding_two_handed` | optional | always (GM rules) | A3 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `begin_srd_controlled_steed_phase`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `lasting_state` | optional | always (caller) | C2 |
| `rider_state` | required | always (caller) | C2 |
| `steed_state` | required | always (caller) | C2 |

### `begin_srd_creature_attack`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `advantage` | required | always (GM rules) | A3 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `attack_mode` | required | always (caller) | C1 |
| `attack_modifier` | required | always (GM rules) | A3 |
| `attack_name` | required | always (caller) | C1 |
| `attack_uses_weapon` | optional | always (GM rules) | A3 |
| `damage_expression` | required | always (GM rules) | A3 |
| `damage_modifier` | required | always (GM rules) | A3 |
| `damage_type` | required | always (caller) | C1 |
| `disadvantage` | required | always (GM rules) | A3 |
| `fear_source_in_sight` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `long_range` | required | always (GM rules) | A3 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `normal_range` | required | always (GM rules) | A3 |
| `request_after_hit_smite` | optional | always (caller) | C1 |
| `target` | required | always (caller) | C2 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_is_charmer` | required | derived when saved | R3 |
| `use_multiattack` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `begin_srd_extended_spell_action`

| Input | Today | After | Why |
|---|---|---|---|
| `all_targets_willing` | optional | always (caller) | C1 |
| `appearance_specs` | optional | always (caller) | C1 |
| `astral_anchor` | optional | always (caller) | C1 |
| `astral_companions` | optional | always (caller) | C1 |
| `caster` | optional | always (caller) | C2 |
| `caster_state` | required | always (caller) | C2 |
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
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `mask_creature_type` | optional | always (caller) | C1 |
| `material_component_available` | optional | always (GM rules) | A3 |
| `material_item_ids` | optional | always (caller) | C1 |
| `material_target_count` | optional | always (GM rules) | A3 |
| `plant_growth_exclusions` | optional | always (caller) | C1 |
| `plant_growth_mode` | optional | always (caller) | C1 |
| `plant_growth_point` | optional | always (caller) | C1 |
| `prayer_targets` | optional | always (caller) | C1 |
| `slot_resource` | optional | always (caller) | C1 |
| `somatic_component_available` | optional | always (GM rules) | A3 |
| `spell` | required | always (caller) | C1 |
| `spell_grant` | optional | always (caller) | C1 |
| `spellbook_readable` | optional | always (GM rules) | A3 |
| `target` | optional | always (caller) | C2 |
| `target_character` | optional | always (caller) | C2 |
| `verbal_component_available` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `begin_srd_otherworldly_forced_movement`

| Input | Today | After | Why |
|---|---|---|---|
| `destination` | required | always (caller) | C1 |
| `lasting_state` | optional | always (caller) | C2 |
| `rider_state` | required | always (caller) | C2 |
| `steed_state` | required | always (caller) | C2 |

### `begin_srd_reaction_retreat`

| Input | Today | After | Why |
|---|---|---|---|
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `begin_srd_rest`

| Input | Today | After | Why |
|---|---|---|---|
| `activity` | required | always (GM rules) | A3 |
| `kind` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `begin_srd_scene_fall`

| Input | Today | After | Why |
|---|---|---|---|
| `fall_cause` | required | always (GM rules) | A3 |
| `target_states` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `begin_srd_spell_action`

| Input | Today | After | Why |
|---|---|---|---|
| `advantage` | optional | always (GM rules) | A3 |
| `all_attack_targets_have_clear_path` | optional | theatre of the mind only | S4 |
| `all_targets_have_clear_path` | optional | theatre of the mind only | S4 |
| `area_object_targets` | optional | always (caller) | C1 |
| `attack_targets_unable_to_see_caster` | optional | theatre of the mind only | S1 |
| `attack_targets_within_5_feet` | optional | theatre of the mind only | S5 |
| `blinded_targets` | optional | always (caller) | C1 |
| `caster` | optional | always (caller) | C2 |
| `caster_can_hear_target` | optional | theatre of the mind only | S1 |
| `caster_can_see_all_targets` | optional | theatre of the mind only | S1 |
| `caster_can_see_target` | optional | theatre of the mind only | S1 |
| `caster_can_touch_all_targets` | optional | theatre of the mind only | S5 |
| `caster_can_touch_target` | optional | theatre of the mind only | S5 |
| `caster_state` | required | always (caller) | C2 |
| `caster_unseen_attack_targets` | optional | theatre of the mind only | S1 |
| `casting_mode` | optional | always (caller) | C1 |
| `charisma_targets` | optional | always (caller) | C1 |
| `close_enemy_can_see_caster` | optional | always (GM rules) | A3 |
| `close_enemy_incapacitated` | optional | always (GM rules) | A3 |
| `cover` | optional | theatre of the mind only | S9 |
| `created_actor_clear_path` | optional | theatre of the mind only | S4 |
| `created_actor_distance` | optional | theatre of the mind only | S2 |
| `created_actor_placement` | optional | always (caller) | C1 |
| `created_actor_space_unoccupied` | optional | theatre of the mind only | S8 |
| `created_actor_space_visible` | optional | theatre of the mind only | S1 |
| `deafened_targets` | optional | always (caller) | C1 |
| `dexterity_targets` | optional | always (caller) | C1 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `dream_messenger` | optional | always (caller) | C2 |
| `enemy_within_5_feet` | optional | always (GM rules) | A3 |
| `force_target` | optional | always (caller) | C2 |
| `forego_save_targets` | optional | always (caller) | C1 |
| `half_cover_targets` | optional | theatre of the mind only | S9 |
| `intelligence_targets` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `mage_hand_caster_distance` | optional | always (GM rules) | A3 |
| `mage_hand_clear_path` | optional | always (GM rules) | A3 |
| `mage_hand_move_distance` | optional | always (GM rules) | A3 |
| `mage_hand_object_contact` | optional | always (GM rules) | A3 |
| `mage_hand_placement` | optional | always (caller) | C1 |
| `material_item_ids` | optional | always (caller) | C1 |
| `object_component_ids` | optional | always (caller) | C1 |
| `origin_distance` | optional | theatre of the mind only | S2 |
| `origin_has_clear_path` | optional | theatre of the mind only | S4 |
| `shatter_object_targets` | optional | always (caller) | C1 |
| `slot_resource` | optional | always (caller) | C1 |
| `somatic_component_available` | optional | always (GM rules) | A3 |
| `spell_grant` | optional | always (caller) | C1 |
| `strength_targets` | optional | always (caller) | C1 |
| `target` | optional | always (caller) | C2 |
| `target_character` | optional | always (caller) | C2 |
| `target_distance` | optional | theatre of the mind only | S2 |
| `targets` | optional | always (caller) | C1 |
| `targets_max_distance` | optional | theatre of the mind only | S2 |
| `three_quarters_cover_targets` | optional | theatre of the mind only | S9 |
| `verbal_component_available` | optional | always (GM rules) | A3 |
| `wisdom_targets` | optional | always (caller) | C1 |
| `wish_target` | optional | always (caller) | C2 |

2 more filled by the host and never shown to the model.

### `begin_srd_spell_cast`

| Input | Today | After | Why |
|---|---|---|---|
| `all_targets_willing` | optional | always (caller) | C1 |
| `appearance_specs` | optional | always (caller) | C1 |
| `astral_anchor` | optional | always (caller) | C1 |
| `astral_companions` | optional | always (caller) | C1 |
| `caster` | optional | always (caller) | C2 |
| `caster_state` | required | always (caller) | C2 |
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
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `mask_creature_type` | optional | always (caller) | C1 |
| `material_component_available` | optional | always (GM rules) | A3 |
| `material_item_ids` | optional | always (caller) | C1 |
| `material_target_count` | optional | always (GM rules) | A3 |
| `plant_growth_exclusions` | optional | always (caller) | C1 |
| `plant_growth_mode` | optional | always (caller) | C1 |
| `plant_growth_point` | optional | always (caller) | C1 |
| `prayer_targets` | optional | always (caller) | C1 |
| `slot_resource` | optional | always (caller) | C1 |
| `somatic_component_available` | optional | always (GM rules) | A3 |
| `spell` | required | always (caller) | C1 |
| `spell_grant` | optional | always (caller) | C1 |
| `spellbook_readable` | optional | always (GM rules) | A3 |
| `target` | optional | always (caller) | C2 |
| `target_character` | optional | always (caller) | C2 |
| `verbal_component_available` | optional | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `cast_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `activity_achievable` | optional | always (GM rules) | A3 |
| `activity_harmful` | optional | always (GM rules) | A3 |
| `activity_words` | optional | always (caller) | C1 |
| `actor_spell_choice` | optional | always (caller) | C1 |
| `actor_spell_weapon` | optional | always (GM rules) | A3 |
| `actor_spell_weapon_hand` | optional | always (GM rules) | A3 |
| `advantage` | optional | always (GM rules) | A3 |
| `affinity_kind` | optional | always (caller) | C1 |
| `affinity_mode` | optional | always (caller) | C1 |
| `alarm_mode` | optional | always (caller) | C1 |
| `all_attack_targets_have_clear_path` | optional | theatre of the mind only | S4 |
| `all_targets_have_clear_path` | optional | theatre of the mind only | S4 |
| `all_targets_in_area` | optional | always (GM rules) | A3 |
| `all_targets_willing` | optional | always (caller) | C1 |
| `animated_actor_ids` | optional | always (caller) | C1 |
| `animated_bodies` | optional | always (caller) | C1 |
| `animated_bones` | optional | always (caller) | C1 |
| `animated_mode` | optional | always (caller) | C1 |
| `animated_object_ids` | optional | always (caller) | C1 |
| `appearance_cube_min` | optional | always (caller) | C1 |
| `appearance_description` | optional | always (caller) | C1 |
| `appearance_position` | optional | always (caller) | C1 |
| `appearance_smell` | optional | always (caller) | C1 |
| `appearance_sound` | optional | always (caller) | C1 |
| `appearance_specs` | optional | always (caller) | C1 |
| `appearance_tactile_kind` | optional | always (caller) | C1 |
| `appearance_terrain_kind` | optional | always (caller) | C1 |
| `area_object_targets` | optional | always (caller) | C1 |
| `astral_anchor` | optional | always (caller) | C1 |
| `astral_companions` | optional | always (caller) | C1 |
| `attack_targets` | optional | always (caller) | C1 |
| `attack_targets_unable_to_see_caster` | optional | theatre of the mind only | S1 |
| `attack_targets_within_5_feet` | optional | theatre of the mind only | S5 |
| `awaken_language` | optional | always (caller) | C1 |
| `awaken_plant_form` | optional | always (caller) | C1 |
| `awaken_subject` | optional | always (caller) | C1 |
| `barrier_exterior_color` | optional | always (caller) | C1 |
| `barrier_interior_light` | optional | always (caller) | C1 |
| `barrier_subject` | optional | always (caller) | C1 |
| `blinded_targets` | optional | always (caller) | C1 |
| `body_vessel_id` | optional | always (caller) | C1 |
| `calm_allies` | optional | always (GM rules) | A3 |
| `calm_indifference_targets` | optional | always (caller) | C1 |
| `calm_indifferent_toward` | optional | always (GM rules) | A3 |
| `caster` | optional | always (caller) | C2 |
| `caster_allies` | optional | always (GM rules) | A3 |
| `caster_can_hear_target` | optional | theatre of the mind only | S1 |
| `caster_can_see_all_targets` | optional | theatre of the mind only | S1 |
| `caster_can_see_origin` | optional | always (GM rules) | A3 |
| `caster_can_see_summon_space` | optional | always (GM rules) | A3 |
| `caster_can_see_target` | optional | theatre of the mind only | S1 |
| `caster_can_touch_all_targets` | optional | theatre of the mind only | S5 |
| `caster_can_touch_target` | optional | theatre of the mind only | S5 |
| `caster_state` | required | always (caller) | C2 |
| `caster_unseen_attack_targets` | optional | theatre of the mind only | S1 |
| `casting_mode` | optional | always (caller) | C1 |
| `celestial_healing_targets` | optional | always (caller) | C1 |
| `celestial_origin_face` | optional | always (caller) | C1 |
| `celestial_searing_targets` | optional | always (caller) | C1 |
| `charisma_targets` | optional | always (caller) | C1 |
| `chosen_ability` | optional | always (caller) | C1 |
| `circle_depiction_depth` | optional | always (caller) | C1 |
| `clone_age` | optional | always (caller) | C1 |
| `close_enemy_can_see_caster` | optional | always (GM rules) | A3 |
| `close_enemy_incapacitated` | optional | always (GM rules) | A3 |
| `command` | optional | always (caller) | C1 |
| `conjured_point` | optional | always (caller) | C1 |
| `conjured_source_id` | optional | always (caller) | C1 |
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
| `cover` | optional | theatre of the mind only | S9 |
| `created_actor_clear_path` | optional | always (GM rules) | A3 |
| `created_actor_distance` | optional | always (GM rules) | A3 |
| `created_actor_height` | optional | always (caller) | C1 |
| `created_actor_lighting` | optional | always (GM rules) | A3 |
| `created_actor_placement` | optional | always (caller) | C1 |
| `created_actor_position` | optional | always (caller) | C1 |
| `created_actor_space_unoccupied` | optional | always (GM rules) | A3 |
| `created_actor_space_visible` | optional | always (GM rules) | A3 |
| `created_creature_type` | optional | always (caller) | C1 |
| `created_individual_id` | optional | always (caller) | C1 |
| `created_undead_actor_ids` | optional | always (caller) | C1 |
| `created_undead_bodies` | optional | always (caller) | C1 |
| `created_undead_form` | optional | always (caller) | C1 |
| `created_undead_mode` | optional | always (caller) | C1 |
| `curse_ability` | optional | always (caller) | C1 |
| `curse_mode` | optional | always (caller) | C1 |
| `deafened_targets` | optional | always (caller) | C1 |
| `delayed_blast_origin` | optional | always (caller) | C1 |
| `demiplane_door_depth` | optional | always (caller) | C1 |
| `demiplane_door_height` | optional | always (caller) | C1 |
| `demiplane_door_width` | optional | always (caller) | C1 |
| `demiplane_face` | optional | always (caller) | C1 |
| `demiplane_material` | optional | always (caller) | C1 |
| `demiplane_room` | optional | always (caller) | C1 |
| `demiplane_surface_id` | optional | always (caller) | C1 |
| `demiplane_wall_thickness` | optional | always (caller) | C1 |
| `dexterity_targets` | optional | always (caller) | C1 |
| `dialogue_position` | optional | always (caller) | C1 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `disintegrate_source_id` | optional | always (caller) | C1 |
| `disintegrate_source_kind` | optional | always (caller) | C1 |
| `divination_connection_item_id` | optional | always (caller) | C1 |
| `divination_contact_target` | optional | always (caller) | C1 |
| `divination_described_by_acquaintance` | optional | always (caller) | C1 |
| `divination_destination` | optional | always (caller) | C1 |
| `divination_event_tick` | optional | always (caller) | C1 |
| `divination_existing_knowledge` | optional | always (caller) | C1 |
| `divination_gm_answer` | optional | always (caller) | C1 |
| `divination_known_beyond_barrier` | optional | always (caller) | C1 |
| `divination_nature_facts` | optional | always (caller) | C1 |
| `divination_nature_setting` | optional | always (caller) | C1 |
| `divination_omen` | optional | always (caller) | C1 |
| `divination_recipient_description` | optional | always (caller) | C1 |
| `divination_scry_connection` | optional | always (caller) | C1 |
| `divination_scry_kind` | optional | always (caller) | C1 |
| `divination_scry_knowledge` | optional | always (caller) | C1 |
| `divination_subject` | optional | always (caller) | C1 |
| `divination_subject_familiar` | optional | always (caller) | C1 |
| `divination_subject_famous` | optional | always (caller) | C1 |
| `divination_subject_met` | optional | always (caller) | C1 |
| `divination_target_knows_caster` | optional | always (caller) | C1 |
| `divination_thought_mode` | optional | always (caller) | C1 |
| `divination_touch_uninterrupted` | optional | always (caller) | C1 |
| `divination_visited_location` | optional | always (caller) | C1 |
| `dream_environment` | optional | always (caller) | C1 |
| `dream_message_words` | optional | always (caller) | C1 |
| `dream_messenger` | optional | always (caller) | C2 |
| `dream_messenger_willing` | optional | always (caller) | C1 |
| `dream_terrifying` | optional | always (caller) | C1 |
| `earth_elevation_change` | optional | always (caller) | C1 |
| `earth_geometry_id` | optional | always (caller) | C1 |
| `earthquake_fissure_axis` | optional | always (caller) | C1 |
| `earthquake_fissure_edges` | optional | always (caller) | C1 |
| `earthquake_fissure_offsets` | optional | always (caller) | C1 |
| `earthquake_fissures` | optional | always (caller) | C1 |
| `earthquake_point` | optional | always (caller) | C1 |
| `earthquake_structures` | optional | always (caller) | C1 |
| `enemy_within_5_feet` | optional | always (GM rules) | A3 |
| `environment_cylinder_face` | optional | always (caller) | C1 |
| `environment_element` | optional | always (caller) | C1 |
| `environment_fire_ring_diameter` | optional | always (caller) | C1 |
| `environment_fire_wall_length` | optional | always (caller) | C1 |
| `environment_fire_wall_shape` | optional | always (caller) | C1 |
| `environment_fire_wall_side` | optional | always (caller) | C1 |
| `environment_flood_rise` | optional | always (caller) | C1 |
| `environment_force_targets` | optional | always (caller) | C1 |
| `environment_ice_push_side` | optional | always (caller) | C1 |
| `environment_include_origin` | optional | always (caller) | C1 |
| `environment_lightning_point` | optional | always (caller) | C1 |
| `environment_origin` | optional | always (caller) | C1 |
| `environment_pack_height` | optional | always (caller) | C1 |
| `environment_pack_id` | optional | always (caller) | C1 |
| `environment_redirect_direction` | optional | always (caller) | C1 |
| `environment_spirit_appearance` | optional | always (caller) | C1 |
| `environment_thorn_wall_length` | optional | always (caller) | C1 |
| `environment_thorn_wall_shape` | optional | always (caller) | C1 |
| `environment_trench_axis` | optional | always (caller) | C1 |
| `environment_trench_width` | optional | always (caller) | C1 |
| `environment_unaffected_targets` | optional | always (caller) | C1 |
| `environment_wall_axis` | optional | always (caller) | C1 |
| `environment_wall_length` | optional | always (caller) | C1 |
| `environment_water_effect` | optional | always (caller) | C1 |
| `environment_water_geometry_id` | optional | always (caller) | C1 |
| `environment_water_side` | optional | always (caller) | C1 |
| `environment_wave_direction` | optional | always (caller) | C1 |
| `environment_weather_direction` | optional | always (caller) | C1 |
| `environment_weather_precipitation_change` | optional | always (caller) | C1 |
| `environment_weather_temperature_change` | optional | always (caller) | C1 |
| `environment_weather_wind_change` | optional | always (caller) | C1 |
| `environment_web_anchor_ids` | optional | always (caller) | C1 |
| `environment_web_layer` | optional | always (caller) | C1 |
| `environment_whirlpool_top_diameter` | optional | always (caller) | C1 |
| `environment_wind_wall_height` | optional | always (caller) | C1 |
| `environment_wind_wall_length` | optional | always (caller) | C1 |
| `environment_wind_wall_thickness` | optional | always (caller) | C1 |
| `eyebite_mode` | optional | always (caller) | C1 |
| `familiar_form_id` | optional | always (caller) | C1 |
| `fey_appearance` | optional | always (caller) | C1 |
| `fey_attack_target` | optional | always (caller) | C1 |
| `fey_height` | optional | always (caller) | C1 |
| `fighting_caster_targets` | optional | always (GM rules) | A3 |
| `fire_bolt_object_facts` | optional | always (GM rules) | A3 |
| `fire_storm_cubes` | optional | always (caller) | C1 |
| `flame_blade_hand` | optional | always (caller) | C1 |
| `force_id` | optional | always (caller) | C1 |
| `force_on_ground` | optional | always (caller) | C1 |
| `force_position` | optional | always (caller) | C1 |
| `force_target` | optional | always (caller) | C2 |
| `forego_save_targets` | optional | always (caller) | C1 |
| `freezing_globe_point` | optional | always (caller) | C1 |
| `freezing_sphere_hold` | optional | always (caller) | C1 |
| `freezing_surface_swimmers` | optional | always (caller) | C1 |
| `freezing_water` | optional | always (caller) | C1 |
| `gate_depiction_depth` | optional | always (caller) | C1 |
| `gate_destination_subject` | optional | always (caller) | C1 |
| `gate_diameter` | optional | always (caller) | C1 |
| `gate_front` | optional | always (caller) | C1 |
| `gate_id` | optional | always (caller) | C1 |
| `geas_command` | optional | always (caller) | C1 |
| `geas_suicidal` | optional | always (GM rules) | A3 |
| `glyph_damage_type` | optional | always (caller) | C1 |
| `glyph_diameter` | optional | always (caller) | C1 |
| `gravity_grab_actors` | optional | always (caller) | C1 |
| `gravity_grab_objects` | optional | always (caller) | C1 |
| `gravity_origin` | optional | always (caller) | C1 |
| `guards_wards_corridors` | optional | always (caller) | C1 |
| `guards_wards_designations` | optional | always (caller) | C1 |
| `guards_wards_height` | optional | always (caller) | C1 |
| `guards_wards_lamps` | optional | always (caller) | C1 |
| `guards_wards_mouths` | optional | always (caller) | C1 |
| `guards_wards_origin` | optional | always (caller) | C1 |
| `guards_wards_other_effect` | optional | always (caller) | C1 |
| `guards_wards_password` | optional | always (caller) | C1 |
| `guards_wards_stairs` | optional | always (caller) | C1 |
| `gust_direction` | optional | always (caller) | C1 |
| `gust_height` | optional | always (caller) | C1 |
| `gust_include_origin` | optional | always (caller) | C1 |
| `half_cover_targets` | optional | theatre of the mind only | S9 |
| `hallow_effect_types` | optional | always (caller) | C1 |
| `hallow_extra` | optional | always (caller) | C1 |
| `hallow_origin` | optional | always (caller) | C1 |
| `hallow_radius` | optional | always (caller) | C1 |
| `hallow_ward_types` | optional | always (caller) | C1 |
| `hand_crush` | optional | always (caller) | C1 |
| `hand_destination` | optional | always (caller) | C1 |
| `hand_height` | optional | always (caller) | C1 |
| `hand_id` | optional | always (caller) | C1 |
| `hand_option` | optional | always (caller) | C1 |
| `hand_position` | optional | always (caller) | C1 |
| `hand_push_feet` | optional | always (caller) | C1 |
| `hand_target` | optional | always (caller) | C2 |
| `healing_allocations` | optional | always (caller) | C1 |
| `heated_object_id` | optional | always (caller) | C1 |
| `hound_lighting` | optional | always (GM rules) | A3 |
| `hound_password` | optional | always (caller) | C1 |
| `ice_storm_ground_zone_ids` | optional | always (caller) | C1 |
| `illumination_color` | optional | always (caller) | C1 |
| `illumination_combined` | optional | always (caller) | C1 |
| `illumination_object` | optional | always (caller) | C1 |
| `illumination_points` | optional | always (caller) | C1 |
| `illumination_position` | optional | always (caller) | C1 |
| `illusion_description` | optional | always (caller) | C1 |
| `illusion_lighting` | optional | always (GM rules) | A3 |
| `illusion_minor_mode` | optional | always (caller) | C1 |
| `illusion_opaque` | optional | always (caller) | C1 |
| `illusion_performance_seconds` | optional | always (caller) | C1 |
| `illusion_position` | optional | always (caller) | C1 |
| `illusion_size` | optional | always (caller) | C1 |
| `illusion_smell` | optional | always (caller) | C1 |
| `illusion_sound` | optional | always (caller) | C1 |
| `illusion_sound_volume` | optional | always (caller) | C1 |
| `illusion_subject_kind` | optional | always (caller) | C1 |
| `illusion_temperature` | optional | always (caller) | C1 |
| `illusion_trigger` | optional | always (caller) | C1 |
| `illusion_trigger_modality` | optional | always (caller) | C1 |
| `imprisonment_component_id` | optional | always (caller) | C1 |
| `imprisonment_demiplane` | optional | always (caller) | C1 |
| `imprisonment_mode` | optional | always (caller) | C1 |
| `imprisonment_trigger` | optional | always (caller) | C1 |
| `imprisonment_trigger_likely_decade` | optional | always (caller) | C1 |
| `imprisonment_trigger_observable` | optional | always (caller) | C1 |
| `information_familiar` | optional | always (caller) | C1 |
| `information_kind` | optional | always (caller) | C1 |
| `information_lighting` | optional | always (GM rules) | A3 |
| `information_obvious_place` | optional | always (caller) | C1 |
| `information_position` | optional | always (caller) | C1 |
| `information_seen_close` | optional | always (caller) | C1 |
| `information_sense` | optional | always (caller) | C1 |
| `information_subject` | optional | always (caller) | C1 |
| `insect_form` | optional | always (caller) | C1 |
| `instant_area_apex` | optional | always (caller) | C1 |
| `instant_area_direction` | optional | always (caller) | C1 |
| `instant_area_height` | optional | always (caller) | C1 |
| `instant_area_include_origin` | optional | always (caller) | C1 |
| `instant_area_up` | optional | always (caller) | C1 |
| `intelligence_targets` | optional | always (caller) | C1 |
| `known_area` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `levitate_rise` | optional | always (caller) | C1 |
| `levitate_subject` | optional | always (caller) | C1 |
| `mage_hand_caster_distance` | optional | always (GM rules) | A3 |
| `mage_hand_clear_path` | optional | always (GM rules) | A3 |
| `mage_hand_move_distance` | optional | always (GM rules) | A3 |
| `mage_hand_object_contact` | optional | always (GM rules) | A3 |
| `mage_hand_placement` | optional | always (caller) | C1 |
| `magic_jar_container` | optional | always (GM rules) | A3 |
| `magic_zone_origin` | optional | always (caller) | C1 |
| `magic_zone_shape` | optional | always (caller) | C1 |
| `magic_zone_side` | optional | always (caller) | C1 |
| `mansion_banquet` | optional | always (caller) | C1 |
| `mansion_designated` | optional | always (caller) | C1 |
| `mansion_door_depth` | optional | always (caller) | C1 |
| `mansion_floor_cells` | optional | always (caller) | C1 |
| `mansion_furnishings` | optional | always (caller) | C1 |
| `mansion_id` | optional | always (caller) | C1 |
| `mansion_lighting` | optional | always (GM rules) | A3 |
| `mansion_servants` | optional | always (caller) | C1 |
| `mansion_wall_thickness` | optional | always (caller) | C1 |
| `mask_chosen_creatures` | optional | always (caller) | C1 |
| `mask_creature_type` | optional | always (caller) | C1 |
| `mask_end_after_rounds` | optional | always (caller) | C1 |
| `mask_end_description` | optional | always (caller) | C1 |
| `mask_object_aura` | optional | always (caller) | C1 |
| `mask_school` | optional | always (caller) | C1 |
| `mask_subject` | optional | always (caller) | C1 |
| `mask_willing` | optional | always (caller) | C1 |
| `material_component_available` | optional | always (GM rules) | A3 |
| `material_item_ids` | optional | always (caller) | C1 |
| `meld_stone_subject` | optional | always (caller) | C1 |
| `memory_event_id` | optional | always (caller) | C1 |
| `memory_mode` | optional | always (caller) | C1 |
| `message_words` | optional | always (caller) | C1 |
| `minor_color` | optional | always (caller) | C1 |
| `minor_cube_face` | optional | always (caller) | C1 |
| `minor_description` | optional | always (caller) | C1 |
| `minor_earth_material` | optional | always (caller) | C1 |
| `minor_earth_mode` | optional | always (caller) | C1 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `minor_form_id` | optional | always (caller) | C1 |
| `minor_mode` | optional | always (caller) | C1 |
| `minor_object_id` | optional | always (caller) | C1 |
| `minor_operation` | optional | always (caller) | C1 |
| `minor_output_id` | optional | always (caller) | C1 |
| `minor_point` | optional | always (caller) | C1 |
| `minor_retire_source_id` | optional | always (caller) | C1 |
| `minor_same_plane` | optional | always (GM rules) | A3 |
| `minor_scent` | optional | always (caller) | C1 |
| `minor_water_mode` | optional | always (caller) | C1 |
| `mirage_corner` | optional | always (caller) | C1 |
| `mirage_description` | optional | always (caller) | C1 |
| `mirage_ground_mode` | optional | always (caller) | C1 |
| `mirage_side_feet` | optional | always (caller) | C1 |
| `mirage_smell` | optional | always (caller) | C1 |
| `mirage_sound` | optional | always (caller) | C1 |
| `mirage_structures` | optional | always (caller) | C1 |
| `mirage_tactile_kind` | optional | always (caller) | C1 |
| `mirage_terrain_changes` | optional | always (caller) | C1 |
| `mirage_terrain_kind` | optional | always (caller) | C1 |
| `mouth_delivery_seconds` | optional | always (caller) | C1 |
| `mouth_repeat` | optional | always (GM rules) | A3 |
| `mouth_words` | optional | always (caller) | C1 |
| `object_break_id` | optional | always (caller) | C1 |
| `object_cells` | optional | always (caller) | C1 |
| `object_component_ids` | optional | always (caller) | C1 |
| `object_container_ids` | optional | always (caller) | C1 |
| `object_craft` | optional | always (caller) | C1 |
| `object_cube_face` | optional | always (caller) | C1 |
| `object_designated_creatures` | optional | always (caller) | C1 |
| `object_extent` | optional | always (caller) | C1 |
| `object_fabricate_layout` | optional | always (caller) | C1 |
| `object_form` | optional | always (caller) | C1 |
| `object_hinges` | optional | always (caller) | C1 |
| `object_latches` | optional | always (caller) | C1 |
| `object_materials` | optional | always (caller) | C1 |
| `object_mode` | optional | always (caller) | C1 |
| `object_output_id` | optional | always (caller) | C1 |
| `object_password` | optional | always (caller) | C1 |
| `object_point` | optional | always (caller) | C1 |
| `object_quantity` | optional | always (caller) | C1 |
| `object_shape` | optional | always (caller) | C1 |
| `object_target_id` | optional | always (caller) | C1 |
| `origin_distance` | optional | always (GM rules) | A3 |
| `origin_has_clear_path` | optional | always (GM rules) | A3 |
| `passwall_depth` | optional | always (caller) | C1 |
| `passwall_face` | optional | always (caller) | C1 |
| `passwall_height` | optional | always (caller) | C1 |
| `passwall_surface_id` | optional | always (caller) | C1 |
| `passwall_width` | optional | always (caller) | C1 |
| `path_location` | optional | always (caller) | C1 |
| `phantasm_damage_appearance` | optional | always (caller) | C1 |
| `phantasm_dangerous` | optional | always (caller) | C1 |
| `phantom_equipment_extents` | optional | always (caller) | C1 |
| `phantom_rider` | optional | always (caller) | C1 |
| `phantom_saddle_height` | optional | always (caller) | C1 |
| `phantom_steed_appearance` | optional | always (caller) | C1 |
| `phantom_steed_height` | optional | always (caller) | C1 |
| `phantom_steed_id` | optional | always (caller) | C1 |
| `phantom_steed_lighting` | optional | always (GM rules) | A3 |
| `phantom_steed_position` | optional | always (caller) | C1 |
| `planar_ally` | optional | always (caller) | C1 |
| `planar_ally_position` | optional | always (caller) | C1 |
| `planar_patron` | optional | always (caller) | C1 |
| `plant_growth_exclusions` | optional | always (caller) | C1 |
| `plant_growth_mode` | optional | always (caller) | C1 |
| `plant_growth_point` | optional | always (caller) | C1 |
| `prismatic_apex` | optional | always (caller) | C1 |
| `prismatic_direction` | optional | always (caller) | C1 |
| `prismatic_include_origin` | optional | always (caller) | C1 |
| `prismatic_wall_axis` | optional | always (caller) | C1 |
| `prismatic_wall_designations` | optional | always (caller) | C1 |
| `prismatic_wall_height` | optional | always (caller) | C1 |
| `prismatic_wall_length` | optional | always (caller) | C1 |
| `prismatic_wall_origin` | optional | always (caller) | C1 |
| `project_image_location` | optional | always (caller) | C1 |
| `projectile_targets` | optional | always (caller) | C1 |
| `reaction_trigger_id` | optional | always (caller) | C1 |
| `recovery_choice` | optional | always (caller) | C1 |
| `recovery_effect` | optional | always (caller) | C1 |
| `recovery_item` | optional | always (caller) | C1 |
| `recovery_position` | optional | always (caller) | C1 |
| `recovery_source_id` | optional | always (caller) | C1 |
| `recovery_spoken_name` | optional | always (caller) | C1 |
| `recovery_surface` | optional | always (caller) | C1 |
| `requested_ally_name` | optional | always (caller) | C1 |
| `return_created_individual` | optional | always (GM rules) | A3 |
| `rider_ability` | optional | always (GM rules) | A3 |
| `rider_pending_action_id` | optional | always (caller) | C1 |
| `rope_trick_door_depth` | optional | always (caller) | C1 |
| `rope_trick_floor_cells` | optional | always (caller) | C1 |
| `rope_trick_id` | optional | always (caller) | C1 |
| `rope_trick_lighting` | optional | always (GM rules) | A3 |
| `rope_trick_rope` | optional | always (caller) | C1 |
| `rope_trick_wall_thickness` | optional | always (caller) | C1 |
| `script_apparent` | optional | always (caller) | C1 |
| `script_handwriting` | optional | always (caller) | C1 |
| `script_language` | optional | always (caller) | C1 |
| `script_original` | optional | always (caller) | C1 |
| `script_readers` | optional | always (caller) | C1 |
| `script_surface` | optional | always (caller) | C1 |
| `secret_chest_ethereal_anchor` | optional | always (caller) | C1 |
| `secret_chest_id` | optional | always (caller) | C1 |
| `secret_chest_replica` | optional | always (caller) | C1 |
| `secure_area_floor_length` | optional | always (caller) | C1 |
| `secure_area_floor_width` | optional | always (caller) | C1 |
| `secure_area_origin` | optional | always (caller) | C1 |
| `secure_area_password` | optional | always (caller) | C1 |
| `secure_area_reverse` | optional | always (caller) | C1 |
| `secure_area_security` | optional | always (caller) | C1 |
| `secure_area_side` | optional | always (caller) | C1 |
| `secure_area_types` | optional | always (caller) | C1 |
| `selected_damage_type` | optional | always (caller) | C1 |
| `selected_restoration_condition` | optional | always (caller) | C1 |
| `selected_skill` | optional | always (caller) | C1 |
| `shatter_object_targets` | optional | always (caller) | C1 |
| `simulacrum_friends` | optional | always (caller) | C1 |
| `simulacrum_pile` | optional | always (caller) | C1 |
| `sleepless_targets` | optional | always (GM rules) | A3 |
| `slot_resource` | optional | always (caller) | C1 |
| `solid_wall_axis` | optional | always (caller) | C1 |
| `solid_wall_origin` | optional | always (caller) | C1 |
| `somatic_component_available` | optional | always (GM rules) | A3 |
| `sorcerous_burst_extra_dice` | optional | always (caller) | C1 |
| `sorcerous_burst_extra_dice_limit` | optional | always (caller) | C1 |
| `spell` | required | always (caller) | C1 |
| `spell_grant` | optional | always (caller) | C1 |
| `spellbook_readable` | optional | always (GM rules) | A3 |
| `storm_cloud_point` | optional | always (caller) | C1 |
| `strength_targets` | optional | always (caller) | C1 |
| `summon_distance` | optional | always (GM rules) | A3 |
| `summon_id` | optional | always (caller) | C1 |
| `summon_space_unoccupied` | optional | always (GM rules) | A3 |
| `sunbeam_apex` | optional | always (caller) | C1 |
| `sunbeam_direction` | optional | always (caller) | C1 |
| `sunbeam_height` | optional | always (caller) | C1 |
| `sunbeam_mote_position` | optional | always (caller) | C1 |
| `sunburst_origin` | optional | always (caller) | C1 |
| `sunburst_plane` | optional | always (caller) | C1 |
| `supply_hand_form_id` | optional | always (caller) | C1 |
| `supply_output_id` | optional | always (caller) | C1 |
| `supply_point` | optional | always (caller) | C1 |
| `symbol_effect` | optional | always (caller) | C1 |
| `target` | optional | always (caller) | C2 |
| `target_can_see_caster` | optional | theatre of the mind only | S1 |
| `target_character` | optional | always (caller) | C2 |
| `target_distance` | optional | theatre of the mind only | S2 |
| `target_willing` | optional | always (caller) | C1 |
| `targets` | optional | always (caller) | C1 |
| `targets_max_distance` | optional | theatre of the mind only | S2 |
| `telekinesis_destination` | optional | always (caller) | C1 |
| `telekinesis_operation` | optional | always (caller) | C1 |
| `telekinesis_subject` | optional | always (caller) | C1 |
| `teleport_holder_willing` | optional | always (caller) | C1 |
| `teleport_object_subject` | optional | always (caller) | C1 |
| `three_quarters_cover_targets` | optional | theatre of the mind only | S9 |
| `thunderwave_unsecured_objects` | optional | always (caller) | C1 |
| `transformation_accept_temporary_hp` | optional | always (GM rules) | A3 |
| `transformation_appearance` | optional | always (caller) | C1 |
| `transformation_equipment` | optional | always (GM rules) | A3 |
| `transformation_form` | optional | always (caller) | C1 |
| `transformation_forms` | optional | always (caller) | C1 |
| `transformation_option` | optional | always (caller) | C1 |
| `transformation_same_basic_shape` | optional | always (caller) | C1 |
| `transformation_same_size` | optional | always (GM rules) | A3 |
| `transformation_seen_before` | optional | always (GM rules) | A3 |
| `travel_companion_destination` | optional | always (caller) | C1 |
| `travel_destination` | optional | always (caller) | C1 |
| `travel_destination_subject` | optional | always (caller) | C1 |
| `travel_exploration_destinations` | optional | always (caller) | C1 |
| `travel_origin_subject` | optional | always (caller) | C1 |
| `travel_prepare_sanctuary` | optional | always (caller) | C1 |
| `trigger_anchor` | optional | always (caller) | C1 |
| `trigger_anchor_kind` | optional | always (caller) | C1 |
| `trigger_approach_feet` | optional | always (caller) | C1 |
| `trigger_creature_types` | optional | always (caller) | C1 |
| `trigger_description` | optional | always (caller) | C1 |
| `trigger_events` | optional | always (caller) | C1 |
| `trigger_exempt_creatures` | optional | always (caller) | C1 |
| `trigger_extent` | optional | always (caller) | C1 |
| `trigger_password` | optional | always (caller) | C1 |
| `trigger_position` | optional | always (caller) | C1 |
| `true_polymorph_body` | optional | always (caller) | C1 |
| `true_polymorph_description` | optional | always (caller) | C1 |
| `true_polymorph_durability` | optional | always (caller) | C1 |
| `true_polymorph_material` | optional | always (caller) | C1 |
| `true_polymorph_mode` | optional | always (caller) | C1 |
| `true_polymorph_object` | optional | always (caller) | C2 |
| `true_polymorph_size` | optional | always (caller) | C1 |
| `true_strike_attack_mode` | optional | always (caller) | C1 |
| `true_strike_damage_choice` | optional | always (caller) | C1 |
| `true_strike_two_handed` | optional | always (caller) | C1 |
| `true_strike_weapon` | optional | always (caller) | C1 |
| `tsunami_axis` | optional | always (caller) | C1 |
| `tsunami_height` | optional | always (caller) | C1 |
| `tsunami_length` | optional | always (caller) | C1 |
| `tsunami_origin` | optional | always (caller) | C1 |
| `tsunami_thickness` | optional | always (caller) | C1 |
| `utility_form_id` | optional | always (caller) | C1 |
| `utility_object_id` | optional | always (caller) | C1 |
| `utility_operation` | optional | always (caller) | C1 |
| `utility_output_id` | optional | always (caller) | C1 |
| `utility_point` | optional | always (caller) | C1 |
| `utility_sapphire_id` | optional | always (caller) | C1 |
| `verbal_component_available` | optional | always (GM rules) | A3 |
| `ward_chosen` | optional | always (caller) | C1 |
| `wisdom_targets` | optional | always (caller) | C1 |
| `wish_spell` | optional | always (caller) | C1 |
| `wish_target` | optional | always (caller) | C2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

3 more filled by the host and never shown to the model.

### `cast_spell_outside_combat`

| Input | Today | After | Why |
|---|---|---|---|
| `advantage` | optional | always (GM rules) | A3 |
| `all_attack_targets_have_clear_path` | optional | theatre of the mind only | S4 |
| `all_targets_have_clear_path` | optional | theatre of the mind only | S4 |
| `area_object_targets` | optional | always (caller) | C1 |
| `attack_targets_unable_to_see_caster` | optional | theatre of the mind only | S1 |
| `attack_targets_within_5_feet` | optional | theatre of the mind only | S5 |
| `blinded_targets` | optional | always (caller) | C1 |
| `caster` | optional | always (caller) | C2 |
| `caster_can_hear_target` | optional | theatre of the mind only | S1 |
| `caster_can_see_all_targets` | optional | theatre of the mind only | S1 |
| `caster_can_see_target` | optional | theatre of the mind only | S1 |
| `caster_can_touch_all_targets` | optional | theatre of the mind only | S5 |
| `caster_can_touch_target` | optional | theatre of the mind only | S5 |
| `caster_state` | required | always (caller) | C2 |
| `caster_unseen_attack_targets` | optional | theatre of the mind only | S1 |
| `casting_mode` | optional | always (caller) | C1 |
| `charisma_targets` | optional | always (caller) | C1 |
| `close_enemy_can_see_caster` | optional | always (GM rules) | A3 |
| `close_enemy_incapacitated` | optional | always (GM rules) | A3 |
| `cover` | optional | theatre of the mind only | S9 |
| `created_actor_clear_path` | optional | theatre of the mind only | S4 |
| `created_actor_distance` | optional | theatre of the mind only | S2 |
| `created_actor_placement` | optional | always (caller) | C1 |
| `created_actor_space_unoccupied` | optional | theatre of the mind only | S8 |
| `created_actor_space_visible` | optional | theatre of the mind only | S1 |
| `deafened_targets` | optional | always (caller) | C1 |
| `dexterity_targets` | optional | always (caller) | C1 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `dream_messenger` | optional | always (caller) | C2 |
| `enemy_within_5_feet` | optional | always (GM rules) | A3 |
| `force_target` | optional | always (caller) | C2 |
| `forego_save_targets` | optional | always (caller) | C1 |
| `half_cover_targets` | optional | theatre of the mind only | S9 |
| `intelligence_targets` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `mage_hand_caster_distance` | optional | always (GM rules) | A3 |
| `mage_hand_clear_path` | optional | always (GM rules) | A3 |
| `mage_hand_move_distance` | optional | always (GM rules) | A3 |
| `mage_hand_object_contact` | optional | always (GM rules) | A3 |
| `mage_hand_placement` | optional | always (caller) | C1 |
| `material_item_ids` | optional | always (caller) | C1 |
| `object_component_ids` | optional | always (caller) | C1 |
| `origin_distance` | optional | theatre of the mind only | S2 |
| `origin_has_clear_path` | optional | theatre of the mind only | S4 |
| `shatter_object_targets` | optional | always (caller) | C1 |
| `slot_resource` | optional | always (caller) | C1 |
| `somatic_component_available` | optional | always (GM rules) | A3 |
| `spell_grant` | optional | always (caller) | C1 |
| `strength_targets` | optional | always (caller) | C1 |
| `target` | optional | always (caller) | C2 |
| `target_character` | optional | always (caller) | C2 |
| `target_distance` | optional | theatre of the mind only | S2 |
| `targets` | optional | always (caller) | C1 |
| `targets_max_distance` | optional | theatre of the mind only | S2 |
| `three_quarters_cover_targets` | optional | theatre of the mind only | S9 |
| `verbal_component_available` | optional | always (GM rules) | A3 |
| `wisdom_targets` | optional | always (caller) | C1 |
| `wish_target` | optional | always (caller) | C2 |

2 more filled by the host and never shown to the model.

### `cast_srd_reaction_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `activity_achievable` | optional | always (GM rules) | A3 |
| `activity_harmful` | optional | always (GM rules) | A3 |
| `activity_words` | optional | always (caller) | C1 |
| `actor_spell_choice` | optional | always (caller) | C1 |
| `actor_spell_weapon` | optional | always (GM rules) | A3 |
| `actor_spell_weapon_hand` | optional | always (GM rules) | A3 |
| `advantage` | optional | always (GM rules) | A3 |
| `affinity_kind` | optional | always (caller) | C1 |
| `affinity_mode` | optional | always (caller) | C1 |
| `alarm_mode` | optional | always (caller) | C1 |
| `all_attack_targets_have_clear_path` | optional | always (GM rules) | A3 |
| `all_targets_have_clear_path` | optional | always (GM rules) | A3 |
| `all_targets_in_area` | optional | always (GM rules) | A3 |
| `all_targets_willing` | optional | always (caller) | C1 |
| `animated_actor_ids` | optional | always (caller) | C1 |
| `animated_bodies` | optional | always (caller) | C1 |
| `animated_bones` | optional | always (caller) | C1 |
| `animated_mode` | optional | always (caller) | C1 |
| `animated_object_ids` | optional | always (caller) | C1 |
| `appearance_cube_min` | optional | always (caller) | C1 |
| `appearance_description` | optional | always (caller) | C1 |
| `appearance_position` | optional | always (caller) | C1 |
| `appearance_smell` | optional | always (caller) | C1 |
| `appearance_sound` | optional | always (caller) | C1 |
| `appearance_specs` | optional | always (caller) | C1 |
| `appearance_tactile_kind` | optional | always (caller) | C1 |
| `appearance_terrain_kind` | optional | always (caller) | C1 |
| `area_object_targets` | optional | always (caller) | C1 |
| `astral_anchor` | optional | always (caller) | C1 |
| `astral_companions` | optional | always (caller) | C1 |
| `attack_targets` | optional | always (caller) | C1 |
| `attack_targets_unable_to_see_caster` | optional | always (GM rules) | A3 |
| `attack_targets_within_5_feet` | optional | always (GM rules) | A3 |
| `awaken_language` | optional | always (caller) | C1 |
| `awaken_plant_form` | optional | always (caller) | C1 |
| `awaken_subject` | optional | always (caller) | C1 |
| `barrier_exterior_color` | optional | always (caller) | C1 |
| `barrier_interior_light` | optional | always (caller) | C1 |
| `barrier_subject` | optional | always (caller) | C1 |
| `blinded_targets` | optional | always (caller) | C1 |
| `body_vessel_id` | optional | always (caller) | C1 |
| `calm_allies` | optional | always (GM rules) | A3 |
| `calm_indifference_targets` | optional | always (caller) | C1 |
| `calm_indifferent_toward` | optional | always (GM rules) | A3 |
| `caster` | optional | always (caller) | C2 |
| `caster_allies` | optional | always (GM rules) | A3 |
| `caster_can_hear_target` | optional | always (GM rules) | A3 |
| `caster_can_see_all_targets` | optional | always (GM rules) | A3 |
| `caster_can_see_origin` | optional | theatre of the mind only | S1 |
| `caster_can_see_summon_space` | optional | always (GM rules) | A3 |
| `caster_can_see_target` | optional | always (GM rules) | A3 |
| `caster_can_touch_all_targets` | optional | always (GM rules) | A3 |
| `caster_can_touch_target` | optional | always (GM rules) | A3 |
| `caster_state` | required | always (caller) | C2 |
| `caster_unseen_attack_targets` | optional | always (GM rules) | A3 |
| `casting_mode` | optional | always (caller) | C1 |
| `celestial_healing_targets` | optional | always (caller) | C1 |
| `celestial_origin_face` | optional | always (caller) | C1 |
| `celestial_searing_targets` | optional | always (caller) | C1 |
| `charisma_targets` | optional | always (caller) | C1 |
| `chosen_ability` | optional | always (caller) | C1 |
| `circle_depiction_depth` | optional | always (caller) | C1 |
| `clone_age` | optional | always (caller) | C1 |
| `close_enemy_can_see_caster` | optional | always (GM rules) | A3 |
| `close_enemy_incapacitated` | optional | always (GM rules) | A3 |
| `command` | optional | always (caller) | C1 |
| `conjured_point` | optional | always (caller) | C1 |
| `conjured_source_id` | optional | always (caller) | C1 |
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
| `cover` | optional | always (GM rules) | A3 |
| `created_actor_height` | optional | always (caller) | C1 |
| `created_actor_lighting` | optional | theatre of the mind only | S6 |
| `created_actor_position` | optional | always (caller) | C1 |
| `created_creature_type` | optional | always (caller) | C1 |
| `created_individual_id` | optional | always (caller) | C1 |
| `created_undead_actor_ids` | optional | always (caller) | C1 |
| `created_undead_bodies` | optional | always (caller) | C1 |
| `created_undead_form` | optional | always (caller) | C1 |
| `created_undead_mode` | optional | always (caller) | C1 |
| `curse_ability` | optional | always (caller) | C1 |
| `curse_mode` | optional | always (caller) | C1 |
| `deafened_targets` | optional | always (caller) | C1 |
| `delayed_blast_origin` | optional | always (caller) | C1 |
| `demiplane_door_depth` | optional | always (caller) | C1 |
| `demiplane_door_height` | optional | always (caller) | C1 |
| `demiplane_door_width` | optional | always (caller) | C1 |
| `demiplane_face` | optional | always (caller) | C1 |
| `demiplane_material` | optional | always (caller) | C1 |
| `demiplane_room` | optional | always (caller) | C1 |
| `demiplane_surface_id` | optional | always (caller) | C1 |
| `demiplane_wall_thickness` | optional | always (caller) | C1 |
| `dexterity_targets` | optional | always (caller) | C1 |
| `dialogue_position` | optional | always (caller) | C1 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `disintegrate_source_id` | optional | always (caller) | C1 |
| `disintegrate_source_kind` | optional | always (caller) | C1 |
| `divination_connection_item_id` | optional | always (caller) | C1 |
| `divination_described_by_acquaintance` | optional | always (caller) | C1 |
| `divination_destination` | optional | always (caller) | C1 |
| `divination_event_tick` | optional | always (caller) | C1 |
| `divination_existing_knowledge` | optional | always (caller) | C1 |
| `divination_gm_answer` | optional | always (caller) | C1 |
| `divination_known_beyond_barrier` | optional | always (caller) | C1 |
| `divination_nature_facts` | optional | always (caller) | C1 |
| `divination_nature_setting` | optional | always (caller) | C1 |
| `divination_omen` | optional | always (caller) | C1 |
| `divination_recipient_description` | optional | always (caller) | C1 |
| `divination_scry_connection` | optional | always (caller) | C1 |
| `divination_scry_kind` | optional | always (caller) | C1 |
| `divination_scry_knowledge` | optional | always (caller) | C1 |
| `divination_subject` | optional | always (caller) | C1 |
| `divination_subject_familiar` | optional | always (caller) | C1 |
| `divination_subject_famous` | optional | always (caller) | C1 |
| `divination_subject_met` | optional | always (caller) | C1 |
| `divination_target_knows_caster` | optional | always (caller) | C1 |
| `divination_thought_mode` | optional | always (caller) | C1 |
| `divination_touch_uninterrupted` | optional | always (caller) | C1 |
| `divination_visited_location` | optional | always (caller) | C1 |
| `dream_environment` | optional | always (caller) | C1 |
| `dream_message_words` | optional | always (caller) | C1 |
| `dream_messenger` | optional | always (caller) | C2 |
| `dream_messenger_willing` | optional | always (caller) | C1 |
| `dream_terrifying` | optional | always (caller) | C1 |
| `earth_elevation_change` | optional | always (caller) | C1 |
| `earth_geometry_id` | optional | always (caller) | C1 |
| `earthquake_fissure_axis` | optional | always (caller) | C1 |
| `earthquake_fissure_edges` | optional | always (caller) | C1 |
| `earthquake_fissure_offsets` | optional | always (caller) | C1 |
| `earthquake_fissures` | optional | always (caller) | C1 |
| `earthquake_point` | optional | always (caller) | C1 |
| `earthquake_structures` | optional | always (caller) | C1 |
| `enemy_within_5_feet` | optional | always (GM rules) | A3 |
| `environment_cylinder_face` | optional | always (caller) | C1 |
| `environment_element` | optional | always (caller) | C1 |
| `environment_fire_ring_diameter` | optional | always (caller) | C1 |
| `environment_fire_wall_length` | optional | always (caller) | C1 |
| `environment_fire_wall_shape` | optional | always (caller) | C1 |
| `environment_fire_wall_side` | optional | always (caller) | C1 |
| `environment_flood_rise` | optional | always (caller) | C1 |
| `environment_force_targets` | optional | always (caller) | C1 |
| `environment_ice_push_side` | optional | always (caller) | C1 |
| `environment_include_origin` | optional | always (caller) | C1 |
| `environment_lightning_point` | optional | always (caller) | C1 |
| `environment_origin` | optional | always (caller) | C1 |
| `environment_pack_height` | optional | always (caller) | C1 |
| `environment_pack_id` | optional | always (caller) | C1 |
| `environment_redirect_direction` | optional | always (caller) | C1 |
| `environment_spirit_appearance` | optional | always (caller) | C1 |
| `environment_thorn_wall_length` | optional | always (caller) | C1 |
| `environment_thorn_wall_shape` | optional | always (caller) | C1 |
| `environment_trench_axis` | optional | always (caller) | C1 |
| `environment_trench_width` | optional | always (caller) | C1 |
| `environment_unaffected_targets` | optional | always (caller) | C1 |
| `environment_wall_axis` | optional | always (caller) | C1 |
| `environment_wall_length` | optional | always (caller) | C1 |
| `environment_water_effect` | optional | always (caller) | C1 |
| `environment_water_geometry_id` | optional | always (caller) | C1 |
| `environment_water_side` | optional | always (caller) | C1 |
| `environment_wave_direction` | optional | always (caller) | C1 |
| `environment_weather_direction` | optional | always (caller) | C1 |
| `environment_weather_precipitation_change` | optional | always (caller) | C1 |
| `environment_weather_temperature_change` | optional | always (caller) | C1 |
| `environment_weather_wind_change` | optional | always (caller) | C1 |
| `environment_whirlpool_top_diameter` | optional | always (caller) | C1 |
| `environment_wind_wall_height` | optional | always (caller) | C1 |
| `environment_wind_wall_length` | optional | always (caller) | C1 |
| `environment_wind_wall_thickness` | optional | always (caller) | C1 |
| `eyebite_mode` | optional | always (caller) | C1 |
| `familiar_form_id` | optional | always (caller) | C1 |
| `fey_appearance` | optional | always (caller) | C1 |
| `fey_attack_target` | optional | always (caller) | C1 |
| `fey_height` | optional | always (caller) | C1 |
| `fighting_caster_targets` | optional | always (GM rules) | A3 |
| `fire_bolt_object_facts` | optional | always (GM rules) | A3 |
| `fire_storm_cubes` | optional | always (caller) | C1 |
| `flame_blade_hand` | optional | always (caller) | C1 |
| `force_id` | optional | always (caller) | C1 |
| `force_on_ground` | optional | always (caller) | C1 |
| `force_position` | optional | always (caller) | C1 |
| `force_target` | optional | always (caller) | C2 |
| `forego_save_targets` | optional | always (caller) | C1 |
| `freezing_globe_point` | optional | always (caller) | C1 |
| `freezing_sphere_hold` | optional | always (caller) | C1 |
| `freezing_surface_swimmers` | optional | always (caller) | C1 |
| `freezing_water` | optional | always (caller) | C1 |
| `gate_depiction_depth` | optional | always (caller) | C1 |
| `gate_destination_subject` | optional | always (caller) | C1 |
| `gate_diameter` | optional | always (caller) | C1 |
| `gate_front` | optional | always (caller) | C1 |
| `gate_id` | optional | always (caller) | C1 |
| `geas_command` | optional | always (caller) | C1 |
| `geas_suicidal` | optional | always (GM rules) | A3 |
| `glyph_damage_type` | optional | always (caller) | C1 |
| `glyph_diameter` | optional | always (caller) | C1 |
| `gravity_grab_actors` | optional | always (caller) | C1 |
| `gravity_grab_objects` | optional | always (caller) | C1 |
| `gravity_origin` | optional | always (caller) | C1 |
| `guards_wards_corridors` | optional | always (caller) | C1 |
| `guards_wards_designations` | optional | always (caller) | C1 |
| `guards_wards_height` | optional | always (caller) | C1 |
| `guards_wards_lamps` | optional | always (caller) | C1 |
| `guards_wards_mouths` | optional | always (caller) | C1 |
| `guards_wards_origin` | optional | always (caller) | C1 |
| `guards_wards_other_effect` | optional | always (caller) | C1 |
| `guards_wards_password` | optional | always (caller) | C1 |
| `guards_wards_stairs` | optional | always (caller) | C1 |
| `gust_direction` | optional | always (caller) | C1 |
| `gust_height` | optional | always (caller) | C1 |
| `gust_include_origin` | optional | always (caller) | C1 |
| `half_cover_targets` | optional | always (GM rules) | A3 |
| `hallow_effect_types` | optional | always (caller) | C1 |
| `hallow_extra` | optional | always (caller) | C1 |
| `hallow_origin` | optional | always (caller) | C1 |
| `hallow_radius` | optional | always (caller) | C1 |
| `hallow_ward_types` | optional | always (caller) | C1 |
| `hand_crush` | optional | always (caller) | C1 |
| `hand_destination` | optional | always (caller) | C1 |
| `hand_height` | optional | always (caller) | C1 |
| `hand_id` | optional | always (caller) | C1 |
| `hand_option` | optional | always (caller) | C1 |
| `hand_position` | optional | always (caller) | C1 |
| `hand_push_feet` | optional | always (caller) | C1 |
| `hand_target` | optional | always (caller) | C2 |
| `healing_allocations` | optional | always (caller) | C1 |
| `heated_object_id` | optional | always (caller) | C1 |
| `hound_lighting` | optional | always (GM rules) | A3 |
| `hound_password` | optional | always (caller) | C1 |
| `ice_storm_ground_zone_ids` | optional | always (caller) | C1 |
| `illumination_color` | optional | always (caller) | C1 |
| `illumination_combined` | optional | always (caller) | C1 |
| `illumination_object` | optional | always (caller) | C1 |
| `illumination_points` | optional | always (caller) | C1 |
| `illumination_position` | optional | always (caller) | C1 |
| `illusion_description` | optional | always (caller) | C1 |
| `illusion_lighting` | optional | always (GM rules) | A3 |
| `illusion_minor_mode` | optional | always (caller) | C1 |
| `illusion_opaque` | optional | always (caller) | C1 |
| `illusion_performance_seconds` | optional | always (caller) | C1 |
| `illusion_position` | optional | always (caller) | C1 |
| `illusion_size` | optional | always (caller) | C1 |
| `illusion_smell` | optional | always (caller) | C1 |
| `illusion_sound` | optional | always (caller) | C1 |
| `illusion_sound_volume` | optional | always (caller) | C1 |
| `illusion_subject_kind` | optional | always (caller) | C1 |
| `illusion_temperature` | optional | always (caller) | C1 |
| `illusion_trigger` | optional | always (caller) | C1 |
| `illusion_trigger_modality` | optional | always (caller) | C1 |
| `imprisonment_component_id` | optional | always (caller) | C1 |
| `imprisonment_demiplane` | optional | always (caller) | C1 |
| `imprisonment_mode` | optional | always (caller) | C1 |
| `imprisonment_trigger` | optional | always (caller) | C1 |
| `imprisonment_trigger_likely_decade` | optional | always (caller) | C1 |
| `imprisonment_trigger_observable` | optional | always (caller) | C1 |
| `information_familiar` | optional | always (caller) | C1 |
| `information_kind` | optional | always (caller) | C1 |
| `information_lighting` | optional | theatre of the mind only | S6 |
| `information_obvious_place` | optional | always (caller) | C1 |
| `information_position` | optional | always (caller) | C1 |
| `information_seen_close` | optional | always (caller) | C1 |
| `information_sense` | optional | always (caller) | C1 |
| `information_subject` | optional | always (caller) | C1 |
| `insect_form` | optional | always (caller) | C1 |
| `intelligence_targets` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `levitate_rise` | optional | always (caller) | C1 |
| `levitate_subject` | optional | always (caller) | C1 |
| `magic_jar_container` | optional | always (GM rules) | A3 |
| `magic_zone_origin` | optional | always (caller) | C1 |
| `magic_zone_shape` | optional | always (caller) | C1 |
| `magic_zone_side` | optional | always (caller) | C1 |
| `mansion_banquet` | optional | always (caller) | C1 |
| `mansion_designated` | optional | always (caller) | C1 |
| `mansion_door_depth` | optional | always (caller) | C1 |
| `mansion_floor_cells` | optional | always (caller) | C1 |
| `mansion_furnishings` | optional | always (caller) | C1 |
| `mansion_id` | optional | always (caller) | C1 |
| `mansion_lighting` | optional | always (GM rules) | A3 |
| `mansion_servants` | optional | always (caller) | C1 |
| `mansion_wall_thickness` | optional | always (caller) | C1 |
| `mask_chosen_creatures` | optional | always (caller) | C1 |
| `mask_creature_type` | optional | always (caller) | C1 |
| `mask_end_after_rounds` | optional | always (caller) | C1 |
| `mask_end_description` | optional | always (caller) | C1 |
| `mask_object_aura` | optional | always (caller) | C1 |
| `mask_school` | optional | always (caller) | C1 |
| `mask_subject` | optional | always (caller) | C1 |
| `mask_willing` | optional | always (caller) | C1 |
| `material_component_available` | optional | always (GM rules) | A3 |
| `material_item_ids` | optional | always (caller) | C1 |
| `meld_stone_subject` | optional | always (caller) | C1 |
| `memory_event_id` | optional | always (caller) | C1 |
| `memory_mode` | optional | always (caller) | C1 |
| `message_words` | optional | always (caller) | C1 |
| `minor_color` | optional | always (caller) | C1 |
| `minor_cube_face` | optional | always (caller) | C1 |
| `minor_description` | optional | always (caller) | C1 |
| `minor_earth_material` | optional | always (caller) | C1 |
| `minor_earth_mode` | optional | always (caller) | C1 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `minor_form_id` | optional | always (caller) | C1 |
| `minor_mode` | optional | always (caller) | C1 |
| `minor_object_id` | optional | always (caller) | C1 |
| `minor_operation` | optional | always (caller) | C1 |
| `minor_output_id` | optional | always (caller) | C1 |
| `minor_point` | optional | always (caller) | C1 |
| `minor_retire_source_id` | optional | always (caller) | C1 |
| `minor_same_plane` | optional | theatre of the mind only | S7 |
| `minor_scent` | optional | always (caller) | C1 |
| `minor_water_mode` | optional | always (caller) | C1 |
| `mirage_corner` | optional | always (caller) | C1 |
| `mirage_description` | optional | always (caller) | C1 |
| `mirage_ground_mode` | optional | always (caller) | C1 |
| `mirage_side_feet` | optional | always (caller) | C1 |
| `mirage_smell` | optional | always (caller) | C1 |
| `mirage_sound` | optional | always (caller) | C1 |
| `mirage_structures` | optional | always (caller) | C1 |
| `mirage_tactile_kind` | optional | always (caller) | C1 |
| `mirage_terrain_changes` | optional | always (caller) | C1 |
| `mirage_terrain_kind` | optional | always (caller) | C1 |
| `mouth_delivery_seconds` | optional | always (caller) | C1 |
| `mouth_repeat` | optional | always (GM rules) | A3 |
| `mouth_words` | optional | always (caller) | C1 |
| `object_break_id` | optional | always (caller) | C1 |
| `object_cells` | optional | always (caller) | C1 |
| `object_component_ids` | optional | always (caller) | C1 |
| `object_container_ids` | optional | always (caller) | C1 |
| `object_craft` | optional | always (caller) | C1 |
| `object_cube_face` | optional | always (caller) | C1 |
| `object_designated_creatures` | optional | always (caller) | C1 |
| `object_extent` | optional | always (caller) | C1 |
| `object_fabricate_layout` | optional | always (caller) | C1 |
| `object_form` | optional | always (caller) | C1 |
| `object_hinges` | optional | always (caller) | C1 |
| `object_latches` | optional | always (caller) | C1 |
| `object_materials` | optional | always (caller) | C1 |
| `object_mode` | optional | always (caller) | C1 |
| `object_output_id` | optional | always (caller) | C1 |
| `object_password` | optional | always (caller) | C1 |
| `object_point` | optional | always (caller) | C1 |
| `object_quantity` | optional | always (caller) | C1 |
| `object_shape` | optional | always (caller) | C1 |
| `object_target_id` | optional | always (caller) | C1 |
| `origin_distance` | optional | theatre of the mind only | S2 |
| `origin_has_clear_path` | optional | theatre of the mind only | S4 |
| `passwall_depth` | optional | always (caller) | C1 |
| `passwall_face` | optional | always (caller) | C1 |
| `passwall_height` | optional | always (caller) | C1 |
| `passwall_surface_id` | optional | always (caller) | C1 |
| `passwall_width` | optional | always (caller) | C1 |
| `path_location` | optional | always (caller) | C1 |
| `phantasm_damage_appearance` | optional | always (caller) | C1 |
| `phantasm_dangerous` | optional | always (caller) | C1 |
| `phantom_equipment_extents` | optional | always (caller) | C1 |
| `phantom_rider` | optional | always (caller) | C1 |
| `phantom_saddle_height` | optional | always (caller) | C1 |
| `phantom_steed_appearance` | optional | always (caller) | C1 |
| `phantom_steed_height` | optional | always (caller) | C1 |
| `phantom_steed_id` | optional | always (caller) | C1 |
| `phantom_steed_lighting` | optional | always (GM rules) | A3 |
| `phantom_steed_position` | optional | always (caller) | C1 |
| `planar_ally` | optional | always (caller) | C1 |
| `planar_ally_position` | optional | always (caller) | C1 |
| `planar_patron` | optional | always (caller) | C1 |
| `plant_growth_exclusions` | optional | always (caller) | C1 |
| `plant_growth_mode` | optional | always (caller) | C1 |
| `plant_growth_point` | optional | always (caller) | C1 |
| `prismatic_apex` | optional | always (caller) | C1 |
| `prismatic_direction` | optional | always (caller) | C1 |
| `prismatic_include_origin` | optional | always (caller) | C1 |
| `prismatic_wall_axis` | optional | always (caller) | C1 |
| `prismatic_wall_designations` | optional | always (caller) | C1 |
| `prismatic_wall_height` | optional | always (caller) | C1 |
| `prismatic_wall_length` | optional | always (caller) | C1 |
| `prismatic_wall_origin` | optional | always (caller) | C1 |
| `project_image_location` | optional | always (caller) | C1 |
| `projectile_targets` | optional | always (caller) | C1 |
| `reaction_trigger_id` | optional | always (caller) | C1 |
| `recovery_choice` | optional | always (caller) | C1 |
| `recovery_effect` | optional | always (caller) | C1 |
| `recovery_item` | optional | always (caller) | C1 |
| `recovery_position` | optional | always (caller) | C1 |
| `recovery_source_id` | optional | always (caller) | C1 |
| `recovery_spoken_name` | optional | always (caller) | C1 |
| `recovery_surface` | optional | always (caller) | C1 |
| `requested_ally_name` | optional | always (caller) | C1 |
| `return_created_individual` | optional | always (GM rules) | A3 |
| `rider_ability` | optional | always (GM rules) | A3 |
| `rider_pending_action_id` | optional | always (caller) | C1 |
| `rope_trick_door_depth` | optional | always (caller) | C1 |
| `rope_trick_floor_cells` | optional | always (caller) | C1 |
| `rope_trick_id` | optional | always (caller) | C1 |
| `rope_trick_lighting` | optional | always (GM rules) | A3 |
| `rope_trick_rope` | optional | always (caller) | C1 |
| `rope_trick_wall_thickness` | optional | always (caller) | C1 |
| `script_apparent` | optional | always (caller) | C1 |
| `script_handwriting` | optional | always (caller) | C1 |
| `script_language` | optional | always (caller) | C1 |
| `script_original` | optional | always (caller) | C1 |
| `script_readers` | optional | always (caller) | C1 |
| `script_surface` | optional | always (caller) | C1 |
| `secret_chest_ethereal_anchor` | optional | always (caller) | C1 |
| `secret_chest_id` | optional | always (caller) | C1 |
| `secret_chest_replica` | optional | always (caller) | C1 |
| `secure_area_floor_length` | optional | always (caller) | C1 |
| `secure_area_floor_width` | optional | always (caller) | C1 |
| `secure_area_origin` | optional | always (caller) | C1 |
| `secure_area_password` | optional | always (caller) | C1 |
| `secure_area_reverse` | optional | always (caller) | C1 |
| `secure_area_security` | optional | always (caller) | C1 |
| `secure_area_side` | optional | always (caller) | C1 |
| `secure_area_types` | optional | always (caller) | C1 |
| `selected_damage_type` | optional | always (caller) | C1 |
| `selected_restoration_condition` | optional | always (caller) | C1 |
| `selected_skill` | optional | always (caller) | C1 |
| `shatter_object_targets` | optional | always (caller) | C1 |
| `simulacrum_friends` | optional | always (caller) | C1 |
| `simulacrum_pile` | optional | always (caller) | C1 |
| `sleepless_targets` | optional | always (GM rules) | A3 |
| `slot_resource` | optional | always (caller) | C1 |
| `solid_wall_axis` | optional | always (caller) | C1 |
| `solid_wall_origin` | optional | always (caller) | C1 |
| `somatic_component_available` | optional | always (GM rules) | A3 |
| `sorcerous_burst_extra_dice` | optional | always (caller) | C1 |
| `sorcerous_burst_extra_dice_limit` | optional | always (caller) | C1 |
| `spell` | required | always (caller) | C1 |
| `spell_grant` | optional | always (caller) | C1 |
| `spellbook_readable` | optional | always (GM rules) | A3 |
| `storm_cloud_point` | optional | always (caller) | C1 |
| `strength_targets` | optional | always (caller) | C1 |
| `summon_distance` | optional | always (GM rules) | A3 |
| `summon_id` | optional | always (caller) | C1 |
| `summon_space_unoccupied` | optional | always (GM rules) | A3 |
| `sunbeam_apex` | optional | always (caller) | C1 |
| `sunbeam_direction` | optional | always (caller) | C1 |
| `sunbeam_height` | optional | always (caller) | C1 |
| `sunbeam_mote_position` | optional | always (caller) | C1 |
| `sunburst_origin` | optional | always (caller) | C1 |
| `sunburst_plane` | optional | always (caller) | C1 |
| `supply_hand_form_id` | optional | always (caller) | C1 |
| `supply_output_id` | optional | always (caller) | C1 |
| `supply_point` | optional | always (caller) | C1 |
| `symbol_effect` | optional | always (caller) | C1 |
| `target` | optional | always (caller) | C2 |
| `target_can_see_caster` | optional | always (GM rules) | A3 |
| `target_character` | optional | always (caller) | C2 |
| `target_distance` | optional | always (GM rules) | A3 |
| `target_willing` | optional | always (caller) | C1 |
| `targets` | optional | always (caller) | C1 |
| `targets_max_distance` | optional | always (GM rules) | A3 |
| `telekinesis_destination` | optional | always (caller) | C1 |
| `telekinesis_operation` | optional | always (caller) | C1 |
| `telekinesis_subject` | optional | always (caller) | C1 |
| `teleport_holder_willing` | optional | always (caller) | C1 |
| `teleport_object_subject` | optional | always (caller) | C1 |
| `three_quarters_cover_targets` | optional | always (GM rules) | A3 |
| `thunderwave_unsecured_objects` | optional | always (caller) | C1 |
| `transformation_accept_temporary_hp` | optional | always (GM rules) | A3 |
| `transformation_appearance` | optional | always (caller) | C1 |
| `transformation_equipment` | optional | always (GM rules) | A3 |
| `transformation_form` | optional | always (caller) | C1 |
| `transformation_forms` | optional | always (caller) | C1 |
| `transformation_option` | optional | always (caller) | C1 |
| `transformation_same_basic_shape` | optional | always (caller) | C1 |
| `transformation_same_size` | optional | always (GM rules) | A3 |
| `transformation_seen_before` | optional | always (GM rules) | A3 |
| `travel_companion_destination` | optional | always (caller) | C1 |
| `travel_destination` | optional | always (caller) | C1 |
| `travel_destination_subject` | optional | always (caller) | C1 |
| `travel_exploration_destinations` | optional | always (caller) | C1 |
| `travel_origin_subject` | optional | always (caller) | C1 |
| `travel_prepare_sanctuary` | optional | always (caller) | C1 |
| `trigger_anchor` | optional | always (caller) | C1 |
| `trigger_anchor_kind` | optional | always (caller) | C1 |
| `trigger_approach_feet` | optional | always (caller) | C1 |
| `trigger_creature_types` | optional | always (caller) | C1 |
| `trigger_description` | optional | always (caller) | C1 |
| `trigger_events` | optional | always (caller) | C1 |
| `trigger_exempt_creatures` | optional | always (caller) | C1 |
| `trigger_extent` | optional | always (caller) | C1 |
| `trigger_password` | optional | always (caller) | C1 |
| `trigger_position` | optional | always (caller) | C1 |
| `true_polymorph_body` | optional | always (caller) | C1 |
| `true_polymorph_description` | optional | always (caller) | C1 |
| `true_polymorph_durability` | optional | always (caller) | C1 |
| `true_polymorph_material` | optional | always (caller) | C1 |
| `true_polymorph_mode` | optional | always (caller) | C1 |
| `true_polymorph_object` | optional | always (caller) | C2 |
| `true_polymorph_size` | optional | always (caller) | C1 |
| `true_strike_attack_mode` | optional | always (caller) | C1 |
| `true_strike_damage_choice` | optional | always (caller) | C1 |
| `true_strike_two_handed` | optional | always (caller) | C1 |
| `true_strike_weapon` | optional | always (caller) | C1 |
| `tsunami_axis` | optional | always (caller) | C1 |
| `tsunami_height` | optional | always (caller) | C1 |
| `tsunami_length` | optional | always (caller) | C1 |
| `tsunami_origin` | optional | always (caller) | C1 |
| `tsunami_thickness` | optional | always (caller) | C1 |
| `utility_form_id` | optional | always (caller) | C1 |
| `utility_object_id` | optional | always (caller) | C1 |
| `utility_operation` | optional | always (caller) | C1 |
| `utility_output_id` | optional | always (caller) | C1 |
| `utility_point` | optional | always (caller) | C1 |
| `utility_sapphire_id` | optional | always (caller) | C1 |
| `verbal_component_available` | optional | always (GM rules) | A3 |
| `ward_chosen` | optional | always (caller) | C1 |
| `wisdom_targets` | optional | always (caller) | C1 |
| `wish_spell` | optional | always (caller) | C1 |
| `wish_target` | optional | always (caller) | C2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

3 more filled by the host and never shown to the model.

### `change_srd_character_shield`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `item` | required | always (caller) | C1 |
| `lasting_state` | optional | always (caller) | C2 |

### `change_srd_equipment`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `item` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (caller) | C1 |
| `slot` | required | always (caller) | C1 |
| `witness_state_ids` | optional | always (caller) | C1 |

3 more filled by the host and never shown to the model.

### `change_srd_transformation`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `appearance` | optional | always (caller) | C1 |
| `form_id` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (caller) | C1 |
| `option` | optional | always (caller) | C1 |
| `same_basic_shape` | optional | always (caller) | C1 |
| `same_size` | optional | always (caller) | C1 |
| `seen_before` | optional | always (caller) | C1 |
| `source_forms` | optional | always (caller) | C1 |
| `source_ids` | optional | always (caller) | C1 |
| `target_character` | optional | always (caller) | C2 |

2 more filled by the host and never shown to the model.

### `check_srd_native_wight_ability`

| Input | Today | After | Why |
|---|---|---|---|
| `ability` | required | always (caller) | C1 |
| `actor_state` | required | always (caller) | C2 |
| `advantage` | optional | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `skill` | optional | always (caller) | C1 |
| `target_number` | required | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `choose_srd_chromatic_orb_leap`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_can_see_target` | optional | always (GM rules) | A3 |
| `caster_state` | required | always (caller) | C2 |
| `close_enemy_can_see_caster` | optional | always (GM rules) | A3 |
| `close_enemy_incapacitated` | optional | always (GM rules) | A3 |
| `cover` | optional | always (GM rules) | A3 |
| `enemy_within_5_feet` | optional | always (GM rules) | A3 |
| `jump_distance` | optional | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `pending_action_id` | required | always (caller) | C1 |
| `target` | optional | always (caller) | C2 |
| `target_can_see_caster` | optional | always (GM rules) | A3 |
| `target_distance` | optional | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `collect_srd_irresistible_dance`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `command_srd_summoned_creature`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `command` | required | always (caller) | C1 |
| `summon_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `communicate_srd_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | optional | always (caller) | C2 |
| `advantage` | optional | always (GM rules) | A3 |
| `channel` | optional | always (caller) | C1 |
| `circumstantial_modifier` | optional | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `hours_ago` | optional | always (GM rules) | A3 |
| `influence_skill` | optional | always (GM rules) | A3 |
| `information_about` | optional | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `language` | optional | always (caller) | C1 |
| `listener_state` | required | always (caller) | C2 |
| `perceived` | optional | always (GM rules) | A3 |
| `purpose` | optional | always (caller) | C1 |
| `speaker_state` | required | always (caller) | C2 |
| `target_number` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `complete_srd_coordinate_movement`

| Input | Today | After | Why |
|---|---|---|---|
| `continue_movement` | required | always (caller) | C1 |
| `lasting_state` | optional | always (caller) | C2 |

### `complete_srd_pending_action`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `pending_action_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `complete_srd_rest`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `target_character` | optional | always (caller) | C2 |
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `continue_srd_extended_spell_action`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `divination_touch_uninterrupted` | optional | always (caller) | C1 |
| `elapsed_rounds` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `material_component_available` | optional | always (GM rules) | A3 |
| `somatic_component_available` | optional | always (GM rules) | A3 |
| `spellbook_readable` | optional | always (GM rules) | A3 |
| `uninterrupted` | optional | always (GM rules) | A3 |
| `verbal_component_available` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `continue_srd_spell_cast`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `divination_touch_uninterrupted` | optional | always (caller) | C1 |
| `elapsed_rounds` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `material_component_available` | optional | always (GM rules) | A3 |
| `somatic_component_available` | optional | always (GM rules) | A3 |
| `spellbook_readable` | optional | always (GM rules) | A3 |
| `uninterrupted` | optional | always (GM rules) | A3 |
| `verbal_component_available` | optional | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `control_srd_mage_hand`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `destination` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `mage_hand_caster_distance` | optional | always (GM rules) | A3 |
| `mage_hand_clear_path` | optional | always (GM rules) | A3 |
| `mage_hand_move_distance` | optional | always (GM rules) | A3 |
| `mage_hand_object_contact` | optional | always (GM rules) | A3 |
| `mage_hand_placement` | optional | always (caller) | C1 |
| `object_id` | optional | always (caller) | C1 |
| `operation` | required | always (caller) | C1 |
| `source_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `d20_test`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `advantage` | optional | always (GM rules) | A3 |
| `circumstantial_modifier` | required | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `fear_source_in_sight` | optional | always (GM rules) | A3 |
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
| `actor_state` | required | always (caller) | C2 |
| `lasting_state` | optional | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `death_saving_throw`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `lasting_state` | optional | always (caller) | C2 |
| `witness_state_ids` | optional | always (GM rules) | A3 |

### `dismiss_srd_divination_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `instance_id` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `spell` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `dismiss_srd_etherealness`

| Input | Today | After | Why |
|---|---|---|---|
| `cast_id` | optional | always (caller) | C1 |
| `caster_state` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `dismiss_srd_illumination_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `spell` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `dismiss_srd_information_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `instance_id` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `spell` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `dismiss_srd_senses_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `spell` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `dismiss_srd_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `cast_id` | optional | always (caller) | C1 |
| `caster_state` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `dismount_srd_otherworldly_steed`

| Input | Today | After | Why |
|---|---|---|---|
| `destination` | optional | always (caller) | C1 |
| `dismount_ground_supported` | optional | always (GM rules) | A3 |
| `dismount_placement` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `lasting_state` | optional | always (caller) | C2 |
| `mount_clear_path` | optional | always (GM rules) | A3 |
| `mount_current_plane` | optional | always (GM rules) | A3 |
| `mount_distance_feet` | optional | always (GM rules) | A3 |
| `mount_guardian_speed_halved` | optional | always (GM rules) | A3 |
| `mount_placement` | optional | always (caller) | C1 |
| `mount_same_plane` | optional | always (GM rules) | A3 |
| `mount_space_unoccupied` | optional | always (GM rules) | A3 |
| `rider_state` | required | always (caller) | C2 |
| `steed_state` | required | always (caller) | C2 |

### `disperse_srd_fog`

| Input | Today | After | Why |
|---|---|---|---|
| `area_id` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `wind_zone_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `end_combat_encounter`

| Input | Today | After | Why |
|---|---|---|---|
| `end_reason` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `lasting_state` | optional | always (caller) | C2 |
| `self_restoration` | optional | always (GM rules) | A3 |
| `witness_state_ids` | optional | always (GM rules) | A3 |

### `end_combat_turn`

| Input | Today | After | Why |
|---|---|---|---|
| `celestial_light_choices` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `lasting_state` | optional | always (caller) | C2 |
| `self_restoration` | optional | always (GM rules) | A3 |
| `witness_state_ids` | optional | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `end_concentration`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |

2 more filled by the host and never shown to the model.

### `end_srd_reaction_retreat`

| Input | Today | After | Why |
|---|---|---|---|
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `escape_srd_grapple_action`

| Input | Today | After | Why |
|---|---|---|---|
| `ability` | required | always (caller) | C1 |
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C2 |
| `advantage` | optional | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `hand_force_id` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `escape_srd_nonmagical_restraint`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `restraint` | required | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `escape_srd_web`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | optional | always (caller) | C2 |
| `actor_state` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `source_id` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `establish_srd_lite_steed_healing_proximity`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `distance_feet` | required | always (GM rules) | A3 |
| `lasting_state` | optional | always (caller) | C2 |
| `same_plane` | required | always (GM rules) | A3 |
| `steed_state` | required | always (caller) | C2 |

### `finish_srd_monster_turn`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `witness_state_ids` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `finish_srd_reaction_retreat`

| Input | Today | After | Why |
|---|---|---|---|
| `route_ended` | optional | always (GM rules) | A3 |
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `help_srd_ability_check_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C2 |
| `ally_state` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `skill` | optional | always (caller) | C1 |
| `tool` | optional | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `help_srd_attack_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C2 |
| `ally_state` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `target_distance` | required | theatre of the mind only | S2 |
| `target_state` | required | always (caller) | C2 |

2 more filled by the host and never shown to the model.

### `hide_srd_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `advantage` | required | always (GM rules) | A3 |
| `circumstantial_modifier` | required | always (GM rules) | A3 |
| `cover` | required | always (GM rules) | A3 |
| `disadvantage` | required | always (GM rules) | A3 |
| `enemy_states` | optional | always (GM rules) | A3 |
| `enemy_within_5_feet` | required | always (GM rules) | A3 |
| `heavily_obscured` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `outside_enemy_line_of_sight` | required | always (GM rules) | A3 |

3 more filled by the host and never shown to the model.

### `influence_srd_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `advantage` | required | always (GM rules) | A3 |
| `circumstantial_modifier` | required | always (GM rules) | A3 |
| `disadvantage` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `skill` | required | always (caller) | C1 |
| `target_number` | required | always (GM rules) | A3 |

4 more filled by the host and never shown to the model.

### `inspect_srd_minor_world_effects`

| Input | Today | After | Why |
|---|---|---|---|
| `subject` | required | always (caller) | C1 |

### `level_up_srd_character`

| Input | Today | After | Why |
|---|---|---|---|
| `build` | required | always (caller) | C1 |
| `character` | required | always (caller) | C2 |
| `character_state` | required | always (caller) | C2 |
| `choices_summary` | required | always (caller) | C1 |
| `class_id` | required | always (caller) | C1 |
| `hp_method` | required | always (caller) | C1 |

### `mount_srd_otherworldly_steed`

| Input | Today | After | Why |
|---|---|---|---|
| `dismount_ground_supported` | optional | always (GM rules) | A3 |
| `dismount_placement` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `lasting_state` | optional | always (caller) | C2 |
| `mount_clear_path` | optional | always (GM rules) | A3 |
| `mount_current_plane` | optional | always (GM rules) | A3 |
| `mount_distance_feet` | optional | always (GM rules) | A3 |
| `mount_guardian_speed_halved` | optional | always (GM rules) | A3 |
| `mount_placement` | optional | always (caller) | C1 |
| `mount_same_plane` | optional | always (GM rules) | A3 |
| `mount_space_unoccupied` | optional | always (GM rules) | A3 |
| `rider_state` | required | always (caller) | C2 |
| `steed_state` | required | always (caller) | C2 |

### `move_srd_scene_creature`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `celestial_entry_choices` | optional | always (caller) | C1 |
| `destination` | required | always (caller) | C1 |
| `difficult_terrain` | optional | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `lasting_state` | optional | always (caller) | C2 |
| `mode` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `observe_srd_information_proxy`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `observer_state` | required | always (caller) | C2 |
| `proxy_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `operate_srd_information_proxy`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `destination` | optional | always (caller) | C1 |
| `modality` | optional | always (GM rules) | A3 |
| `spell` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `pause_srd_controlled_steed_phase`

| Input | Today | After | Why |
|---|---|---|---|
| `rider_state` | required | always (caller) | C2 |
| `steed_state` | required | always (caller) | C2 |

### `prepare_srd_coordinate_opportunity`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_can_see_target` | required | always (GM rules) | A3 |
| `attack_ability` | optional | always (GM rules) | A3 |
| `attack_modifier` | optional | always (GM rules) | A3 |
| `damage_dice_count` | optional | always (GM rules) | A3 |
| `damage_die_size` | optional | always (GM rules) | A3 |
| `damage_modifier` | optional | always (GM rules) | A3 |
| `damage_type` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `lasting_state` | optional | always (caller) | C2 |
| `mounted` | optional | derived when saved | R1 |
| `other_wielded_weapons` | optional | always (GM rules) | A3 |
| `reactor_state` | required | always (caller) | C2 |
| `take_reaction` | required | always (caller) | C1 |
| `target_can_see_actor` | required | always (GM rules) | A3 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `weapon` | optional | always (caller) | C1 |
| `wielding_two_handed` | optional | always (GM rules) | A3 |
| `witness_state_ids` | optional | always (GM rules) | A3 |

### `prepare_srd_creature`

| Input | Today | After | Why |
|---|---|---|---|
| `armor_class` | required | always (caller) | C1 |
| `cantrip_scaling_level` | optional | always (caller) | C1 |
| `challenge_rating_eighths` | optional | always (caller) | C1 |
| `charisma_save` | optional | always (caller) | C1 |
| `charisma_score` | required | always (caller) | C1 |
| `constitution_save` | optional | always (caller) | C1 |
| `constitution_score` | required | always (caller) | C1 |
| `creature_id` | required | always (caller) | C1 |
| `creature_type` | optional | always (caller) | C1 |
| `damage_immunities` | optional | always (caller) | C1 |
| `damage_resistances` | optional | always (caller) | C1 |
| `damage_vulnerabilities` | optional | always (caller) | C1 |
| `dexterity_save` | optional | always (caller) | C1 |
| `dexterity_score` | required | always (caller) | C1 |
| `equipment` | optional | always (caller) | C1 |
| `flying_speed` | optional | always (caller) | C1 |
| `hit_points` | required | always (caller) | C1 |
| `initiative_modifier` | required | always (caller) | C1 |
| `intelligence_save` | optional | always (caller) | C1 |
| `intelligence_score` | required | always (caller) | C1 |
| `inventory` | optional | always (caller) | C1 |
| `melee_reach` | optional | always (caller) | C1 |
| `multiattack` | optional | always (caller) | C1 |
| `name` | required | always (caller) | C1 |
| `native_hit_dice_count` | optional | always (caller) | C1 |
| `native_hit_die_size` | optional | always (caller) | C1 |
| `proficiency_bonus` | optional | always (caller) | C1 |
| `saving_throw_proficiencies` | optional | always (caller) | C1 |
| `size_rank` | required | always (caller) | C1 |
| `skill_checks` | optional | always (caller) | C1 |
| `skill_proficiencies` | optional | always (caller) | C1 |
| `source` | required | always (caller) | C1 |
| `speed` | required | always (caller) | C1 |
| `spell_attack_bonus` | optional | always (caller) | C1 |
| `spell_component_exemptions` | optional | always (caller) | C1 |
| `spell_materials` | optional | always (caller) | C1 |
| `spell_save_dc` | optional | always (caller) | C1 |
| `spellcasting_ability` | optional | always (caller) | C1 |
| `spellcasting_modifier` | optional | always (caller) | C1 |
| `spells` | optional | always (caller) | C1 |
| `strength_save` | optional | always (caller) | C1 |
| `strength_score` | required | always (caller) | C1 |
| `wisdom_save` | optional | always (caller) | C1 |
| `wisdom_score` | required | always (caller) | C1 |

### `prepare_srd_spell_object`

| Input | Today | After | Why |
|---|---|---|---|
| `durability` | required | always (caller) | C1 |
| `magic_status` | optional | always (caller) | C1 |
| `material` | required | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |
| `size` | required | always (caller) | C1 |

### `prepare_srd_spells`

| Input | Today | After | Why |
|---|---|---|---|
| `caster` | required | always (caller) | C2 |
| `caster_state` | required | always (caller) | C2 |
| `source` | required | always (caller) | C1 |
| `spellbook_available` | optional | always (caller) | C1 |
| `spells` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `prepare_srd_weapon_set`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `lasting_state` | optional | always (caller) | C2 |
| `loadout` | required | always (caller) | C1 |

### `query_srd_information_spell`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `current_place` | optional | always (caller) | C1 |
| `current_plane` | optional | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `mode` | optional | always (caller) | C1 |
| `spell` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `query_srd_thunderwave_sound`

| Input | Today | After | Why |
|---|---|---|---|
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `listener_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `read_srd_carried_item_size`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `item` | required | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `read_srd_creature_attitude`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `toward_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `read_srd_passive_perception`

| Input | Today | After | Why |
|---|---|---|---|
| `base_passive_perception` | optional | always (GM rules) | A3 |
| `target_state` | required | always (caller) | C2 |

### `read_srd_transformed_appearance`

| Input | Today | After | Why |
|---|---|---|---|
| `distance` | required | theatre of the mind only | S2 |
| `observer_state` | required | always (caller) | C2 |
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `read_srd_truth_zone_outcomes`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `outcome_offset` | optional | always (caller) | C1 |
| `source_id` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `record_srd_actor_base_size`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `record_srd_banishment_plane`

| Input | Today | After | Why |
|---|---|---|---|
| `creature_type` | required | always (caller) | C1 |
| `destination_subjects` | required | always (caller) | C1 |

### `record_srd_body_vessel`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `interior_feet` | required | always (caller) | C1 |
| `lasting_state` | optional | always (caller) | C2 |
| `material_item_id` | required | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |
| `sealed` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `record_srd_contingency_world_fact`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `fact_tag` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `record_srd_control_held_items`

| Input | Today | After | Why |
|---|---|---|---|
| `held_attack_names` | optional | always (caller) | C1 |
| `held_items` | required | always (caller) | C1 |
| `target_state` | required | always (caller) | C2 |

### `record_srd_creature_relationship`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `attitude` | required | always (caller) | C1 |
| `is_ally` | optional | always (caller) | C1 |
| `toward_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `record_srd_creature_skill_checks`

| Input | Today | After | Why |
|---|---|---|---|
| `skill_checks` | required | always (caller) | C1 |
| `target_state` | required | always (caller) | C2 |

### `record_srd_cursed_item`

| Input | Today | After | Why |
|---|---|---|---|
| `attuned` | required | always (caller) | C1 |
| `item` | required | always (caller) | C1 |
| `target_state` | required | always (caller) | C2 |

### `record_srd_deceased_body`

| Input | Today | After | Why |
|---|---|---|---|
| `body_available` | required | always (caller) | C1 |
| `death_tick` | required | always (caller) | C1 |
| `living_creature_type` | required | always (caller) | C1 |
| `mouth_present` | optional | always (caller) | C1 |
| `name` | required | always (caller) | C1 |
| `old_age` | required | always (caller) | C1 |
| `soul_willing` | required | always (caller) | C1 |
| `target_state` | required | always (caller) | C2 |
| `thawed` | optional | always (caller) | C1 |
| `vital_parts_present` | required | always (caller) | C1 |

### `record_srd_demiplane_room_knowledge`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `nature_and_contents_known` | required | always (caller) | C1 |
| `room_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `record_srd_earth_material`

| Input | Today | After | Why |
|---|---|---|---|
| `geometry_id` | required | always (caller) | C1 |
| `material` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `record_srd_find_path_location`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_plane` | optional | always (caller) | C1 |
| `actor_state` | required | always (caller) | C2 |
| `familiar` | required | always (caller) | C1 |
| `location_name` | required | always (caller) | C1 |
| `location_plane` | optional | always (caller) | C1 |
| `location_subject` | required | always (caller) | C1 |
| `specific` | required | always (caller) | C1 |
| `stationary` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `record_srd_find_path_routes`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `current_place` | required | always (caller) | C1 |
| `current_plane` | required | always (caller) | C1 |
| `destination_subject` | required | always (caller) | C1 |
| `direction` | required | always (caller) | C1 |
| `distance_feet` | required | always (caller) | C1 |
| `lasting_state` | optional | always (caller) | C2 |
| `routes` | required | always (caller) | C1 |
| `source_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `record_srd_food_and_drink`

| Input | Today | After | Why |
|---|---|---|---|
| `drink` | required | always (caller) | C1 |
| `food` | required | always (caller) | C1 |
| `nonmagical` | required | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |
| `poisoned` | required | always (caller) | C1 |
| `rotten` | required | always (caller) | C1 |

### `record_srd_hand_sized_form`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `extent` | required | always (caller) | C1 |
| `fiction` | required | always (caller) | C1 |
| `form_id` | required | always (caller) | C1 |
| `kind` | required | always (caller) | C1 |

### `record_srd_imprisonment_statuette`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `depicts_target` | required | always (caller) | C1 |
| `material_id` | required | always (caller) | C1 |
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `record_srd_information_world_facts`

| Input | Today | After | Why |
|---|---|---|---|
| `candidates` | required | always (caller) | C1 |
| `caster_state` | required | always (caller) | C2 |
| `coverage_feet` | required | always (caller) | C1 |
| `current_place` | required | always (caller) | C1 |
| `current_plane` | required | always (caller) | C1 |
| `spell` | required | always (caller) | C1 |

### `record_srd_levitate_object_looseness`

| Input | Today | After | Why |
|---|---|---|---|
| `loose` | required | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |

### `record_srd_levitate_surface_grip`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `contact_point` | required | always (caller) | C1 |
| `contact_within_reach` | required | always (caller) | C1 |
| `face` | required | always (caller) | C1 |
| `source_id` | required | always (caller) | C1 |
| `surface_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `record_srd_life_event`

| Input | Today | After | Why |
|---|---|---|---|
| `description` | optional | always (caller) | C1 |
| `end_tick` | required | always (caller) | C1 |
| `event_id` | required | always (caller) | C1 |
| `start_tick` | required | always (caller) | C1 |
| `target_state` | required | always (caller) | C2 |
| `window_only` | optional | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `record_srd_lite_exploration_object`

| Input | Today | After | Why |
|---|---|---|---|
| `carried_by` | optional | always (caller) | C1 |
| `extent` | required | always (caller) | C1 |
| `fiction` | required | always (caller) | C1 |
| `lasting_state` | optional | always (caller) | C2 |
| `movement` | optional | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |
| `size_rank` | required | always (caller) | C1 |
| `visibility` | optional | always (caller) | C1 |
| `worn_by` | optional | always (caller) | C1 |

### `record_srd_lite_steed_disappearance_facts`

| Input | Today | After | Why |
|---|---|---|---|
| `established_cargo_drop` | optional | always (caller) | C1 |
| `established_clear_descent` | optional | always (caller) | C1 |
| `established_feather_relations` | optional | always (caller) | C1 |
| `established_landing_supported` | required | always (caller) | C1 |
| `established_plane` | required | always (caller) | C1 |
| `established_rider_current_placement` | optional | always (caller) | C1 |
| `established_rider_fall_distance` | optional | always (caller) | C1 |
| `established_rider_landing` | optional | always (caller) | C1 |
| `established_steed_placement` | required | always (caller) | C1 |
| `lasting_state` | optional | always (caller) | C2 |
| `steed_state` | required | always (caller) | C2 |

### `record_srd_local_weather_forecast`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `forecast` | required | always (caller) | C1 |

### `record_srd_magic_jar_container`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `lasting_state` | optional | always (caller) | C2 |
| `material_item_id` | required | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `record_srd_map_time_of_day`

| Input | Today | After | Why |
|---|---|---|---|
| `phase` | required | always (caller) | C1 |
| `plane` | required | always (caller) | C1 |

### `record_srd_minor_world_subject`

| Input | Today | After | Why |
|---|---|---|---|
| `exposed` | optional | always (caller) | C1 |
| `held_open` | optional | always (caller) | C1 |
| `kind` | required | always (caller) | C1 |
| `lit` | optional | always (caller) | C1 |
| `nonliving` | required | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |

### `record_srd_native_wight_body_destruction`

| Input | Today | After | Why |
|---|---|---|---|
| `corpse_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `record_srd_object_access`

| Input | Today | After | Why |
|---|---|---|---|
| `barred` | required | always (caller) | C1 |
| `closed` | required | always (caller) | C1 |
| `locks` | required | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |
| `object_kind` | required | always (caller) | C1 |
| `stuck` | required | always (caller) | C1 |

### `record_srd_object_attachment`

| Input | Today | After | Why |
|---|---|---|---|
| `fixed_to_surface` | required | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `record_srd_object_break`

| Input | Today | After | Why |
|---|---|---|---|
| `break_id` | required | always (caller) | C1 |
| `break_max` | required | always (caller) | C1 |
| `break_min` | required | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |

### `record_srd_object_container`

| Input | Today | After | Why |
|---|---|---|---|
| `capacity_gallons` | required | always (caller) | C1 |
| `food_capacity_pounds` | optional | always (caller) | C1 |
| `food_pounds` | optional | always (caller) | C1 |
| `is_open` | required | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |
| `water_gallons` | required | always (caller) | C1 |

### `record_srd_object_holder`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `held_as` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `record_srd_object_material`

| Input | Today | After | Why |
|---|---|---|---|
| `magical` | optional | always (caller) | C1 |
| `material` | required | always (caller) | C1 |
| `materials` | optional | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |
| `raw_stock` | required | always (caller) | C1 |

### `record_srd_object_utility_facts`

| Input | Today | After | Why |
|---|---|---|---|
| `inventory_item` | optional | always (caller) | C1 |
| `manufactured` | required | always (caller) | C1 |
| `metal` | required | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |
| `object_kind` | required | always (caller) | C1 |
| `weight_pounds` | required | always (caller) | C1 |

### `record_srd_ordinary_flame`

| Input | Today | After | Why |
|---|---|---|---|
| `burning` | optional | always (caller) | C1 |
| `exposed` | required | always (caller) | C1 |
| `flammability` | optional | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |

### `record_srd_planar_patron`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `lasting_state` | optional | always (caller) | C2 |
| `loyal_actor_ids` | required | always (caller) | C1 |
| `patron_id` | required | always (caller) | C1 |
| `patron_name` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `record_srd_reverse_gravity_anchoring`

| Input | Today | After | Why |
|---|---|---|---|
| `anchored` | required | always (caller) | C1 |
| `fall_direction` | optional | always (caller) | C1 |
| `fall_distance` | optional | always (caller) | C1 |
| `fall_obstacle_id` | optional | always (caller) | C1 |
| `grabbable` | required | always (caller) | C1 |
| `subject` | required | always (caller) | C1 |

### `record_srd_rope_length`

| Input | Today | After | Why |
|---|---|---|---|
| `length_feet` | required | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |

### `record_srd_scene_hand_occupancy`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `hand_capacity` | required | always (caller) | C1 |
| `holdings` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `record_srd_scene_sight_origin`

| Input | Today | After | Why |
|---|---|---|---|
| `lasting_state` | optional | always (caller) | C2 |
| `observer_state` | required | always (caller) | C2 |
| `offset` | required | always (caller) | C1 |

### `record_srd_secret_chest_components`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `chest_id` | required | always (caller) | C1 |
| `chest_material_id` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (caller) | C1 |
| `replica_id` | required | always (caller) | C1 |
| `replica_material_id` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `record_srd_severed_body_part`

| Input | Today | After | Why |
|---|---|---|---|
| `part_id` | required | always (caller) | C1 |
| `part_name` | required | always (caller) | C1 |
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `record_srd_soul_disposition`

| Input | Today | After | Why |
|---|---|---|---|
| `free` | required | always (caller) | C1 |
| `target_state` | required | always (caller) | C2 |
| `willing` | required | always (caller) | C1 |

### `record_srd_spell_material_object`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `material_item_id` | required | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |

### `record_srd_telekinesis_object_size`

| Input | Today | After | Why |
|---|---|---|---|
| `object_id` | required | always (caller) | C1 |
| `size` | required | always (caller) | C1 |

### `record_srd_teleport_destination`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `destination_subject` | required | always (caller) | C1 |
| `familiarity` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `record_srd_teleport_similar_area`

| Input | Today | After | Why |
|---|---|---|---|
| `destination_subject` | required | always (caller) | C1 |
| `similar_subject` | required | always (caller) | C1 |

### `record_srd_water_body`

| Input | Today | After | Why |
|---|---|---|---|
| `body_category` | optional | always (caller) | C1 |
| `flow` | required | always (caller) | C1 |
| `geometry_id` | required | always (caller) | C1 |
| `terrain_flow_direction` | optional | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `record_srd_water_vehicle`

| Input | Today | After | Why |
|---|---|---|---|
| `object_id` | required | always (caller) | C1 |
| `size` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `record_srd_wind_flame_protection`

| Input | Today | After | Why |
|---|---|---|---|
| `object_id` | required | always (caller) | C1 |
| `protected` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `release_srd_unresolved_spell_cast`

| Input | Today | After | Why |
|---|---|---|---|
| `pending_action_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `resolve_adjudicated_creature_attack`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `advantage` | required | always (GM rules) | A3 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `attack_mode` | required | always (caller) | C1 |
| `attack_modifier` | required | always (GM rules) | A3 |
| `attack_name` | required | always (caller) | C1 |
| `attack_uses_weapon` | optional | always (GM rules) | A3 |
| `damage_expression` | required | always (GM rules) | A3 |
| `damage_modifier` | required | always (GM rules) | A3 |
| `damage_type` | required | always (caller) | C1 |
| `disadvantage` | required | always (GM rules) | A3 |
| `fear_source_in_sight` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `long_range` | required | always (GM rules) | A3 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `normal_range` | required | always (GM rules) | A3 |
| `target` | required | always (caller) | C2 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_is_charmer` | required | derived when saved | R3 |
| `use_multiattack` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `resolve_combat_attack`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `advantage` | required | always (GM rules) | A3 |
| `attack_ability` | required | always (GM rules) | A3 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `attack_mode` | required | always (caller) | C1 |
| `attack_sequence` | required | always (GM rules) | A3 |
| `circumstantial_modifier` | required | always (GM rules) | A3 |
| `disadvantage` | required | always (GM rules) | A3 |
| `fear_source_in_sight` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `lasting_state` | optional | always (caller) | C2 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `mounted` | required | derived when saved | R1 |
| `other_wielded_weapons` | optional | always (GM rules) | A3 |
| `shillelagh_damage_type` | optional | always (caller) | C1 |
| `stunning_forego_save` | optional | always (caller) | C1 |
| `target` | required | always (caller) | C2 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_is_charmer` | required | derived when saved | R3 |
| `use_graze_on_miss` | required | always (caller) | C1 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `use_shillelagh_ability` | optional | always (caller) | C1 |
| `use_stunning_strike` | optional | always (caller) | C1 |
| `weapon` | optional | always (caller) | C1 |
| `weapon_hand` | optional | always (caller) | C1 |
| `wielding_two_handed` | optional | always (GM rules) | A3 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

1 more filled by the host and never shown to the model.

### `resolve_combat_attack_followup`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_can_see_target` | required | theatre of the mind only | S1 |
| `advantage` | required | always (GM rules) | A3 |
| `attack_ability` | required | always (GM rules) | A3 |
| `attack_distance` | required | theatre of the mind only | S2 |
| `attack_mode` | required | always (caller) | C1 |
| `attack_sequence` | required | always (GM rules) | A3 |
| `circumstantial_modifier` | required | always (GM rules) | A3 |
| `disadvantage` | required | always (GM rules) | A3 |
| `fear_source_in_sight` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `mounted` | required | derived when saved | R1 |
| `other_wielded_weapons` | optional | always (GM rules) | A3 |
| `shillelagh_damage_type` | optional | always (caller) | C1 |
| `stunning_forego_save` | optional | always (caller) | C1 |
| `target` | required | always (caller) | C2 |
| `target_can_see_actor` | required | theatre of the mind only | S1 |
| `target_is_charmer` | required | derived when saved | R3 |
| `use_graze_on_miss` | required | always (caller) | C1 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `use_shillelagh_ability` | optional | always (caller) | C1 |
| `use_stunning_strike` | optional | always (caller) | C1 |
| `weapon` | optional | always (caller) | C1 |
| `weapon_hand` | optional | always (caller) | C1 |
| `wielding_two_handed` | optional | always (GM rules) | A3 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

2 more filled by the host and never shown to the model.

### `resolve_monk_bonus_strike`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_can_see_target` | required | always (GM rules) | A3 |
| `advantage` | optional | always (GM rules) | A3 |
| `attack_ability` | optional | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `distance` | required | theatre of the mind only | S2 |
| `effect` | required | always (GM rules) | A3 |
| `fear_source_in_sight` | required | always (GM rules) | A3 |
| `hand_free` | optional | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `open_hand_effect` | optional | always (caller) | C1 |
| `open_hand_forego_save` | optional | always (caller) | C1 |
| `open_hand_push_feet` | optional | always (caller) | C1 |
| `other_wielded_weapons` | optional | always (GM rules) | A3 |
| `sequence` | required | always (GM rules) | A3 |
| `stunning_forego_save` | optional | always (caller) | C1 |
| `target_can_see_actor` | required | always (GM rules) | A3 |
| `target_forego_save` | optional | always (caller) | C1 |
| `target_is_charmer` | required | derived when saved | R3 |
| `target_save_ability` | optional | always (GM rules) | A3 |
| `target_state` | required | always (caller) | C2 |
| `unarmed_damage_type` | optional | always (caller) | C1 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `use_stunning_strike` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

3 more filled by the host and never shown to the model.

### `resolve_opportunity_attack`

| Input | Today | After | Why |
|---|---|---|---|
| `advantage` | required | always (GM rules) | A3 |
| `attack_uses_weapon` | optional | always (GM rules) | A3 |
| `disadvantage` | required | always (GM rules) | A3 |
| `fear_source_in_sight` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `stunning_forego_save` | optional | always (caller) | C1 |
| `target_is_charmer` | required | always (GM rules) | A3 |
| `use_stunning_strike` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `resolve_srd_condition_saving_throw`

| Input | Today | After | Why |
|---|---|---|---|
| `ability` | required | always (caller) | C1 |
| `circumstantial_modifier` | optional | always (GM rules) | A3 |
| `condition` | required | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `source_save_dc` | required | always (GM rules) | A3 |
| `source_state_id` | optional | always (caller) | C1 |
| `target` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `resolve_srd_control_activity`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `completed` | required | always (GM rules) | A3 |
| `completion_evidence` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `source_id` | required | always (caller) | C1 |
| `task_kind` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `resolve_srd_control_order`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `blocked_route` | optional | always (GM rules) | A3 |
| `caster_state` | required | always (caller) | C2 |
| `destination` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `mode` | optional | always (caller) | C1 |
| `safe_route` | required | always (GM rules) | A3 |
| `shortest_route` | required | always (GM rules) | A3 |
| `source_id` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `resolve_srd_fall`

| Input | Today | After | Why |
|---|---|---|---|
| `advantage` | optional | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `distance` | required | always (GM rules) | A3 |
| `fear_source_in_sight` | optional | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `landing` | optional | always (GM rules) | A3 |
| `reaction` | optional | always (caller) | C1 |
| `target_state` | required | always (caller) | C2 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

1 more filled by the host and never shown to the model.

### `resolve_srd_fear_turn`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `can_flee` | required | always (GM rules) | A3 |
| `destination` | optional | always (caller) | C1 |
| `flee_distance` | optional | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `moves_away` | optional | always (caller) | C1 |
| `route_blocked` | optional | always (GM rules) | A3 |
| `safe_route` | required | always (GM rules) | A3 |
| `visible_fear_casters` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `resolve_srd_otherworldly_mount_balance`

| Input | Today | After | Why |
|---|---|---|---|
| `destination` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `lasting_state` | optional | always (caller) | C2 |
| `pending_action_id` | required | always (caller) | C1 |
| `rider_state` | required | always (caller) | C2 |
| `steed_state` | required | always (caller) | C2 |

### `resolve_srd_scene_relation`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `target_state` | required | always (caller) | C2 |

2 more filled by the host and never shown to the model.

### `resolve_srd_sight`

| Input | Today | After | Why |
|---|---|---|---|
| `ability` | optional | always (caller) | C1 |
| `advantage` | optional | always (GM rules) | A3 |
| `circumstantial_modifier` | optional | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `distance` | required | always (GM rules) | A3 |
| `lighting` | required | always (GM rules) | A3 |
| `magically_transformed` | optional | always (GM rules) | A3 |
| `npc_modifier` | optional | always (GM rules) | A3 |
| `observer` | optional | always (caller) | C2 |
| `observer_state` | required | always (caller) | C2 |
| `obstruction` | required | always (GM rules) | A3 |
| `subject_ethereal` | optional | always (caller) | C1 |
| `subject_invisible` | optional | always (caller) | C1 |
| `subject_state` | optional | always (caller) | C2 |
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
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `use_multiattack` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `resolve_unarmed_opportunity_attack`

| Input | Today | After | Why |
|---|---|---|---|
| `advantage` | optional | always (GM rules) | A3 |
| `attack_ability` | optional | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `effect` | required | always (GM rules) | A3 |
| `fear_source_in_sight` | required | always (GM rules) | A3 |
| `hand_free` | optional | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `other_wielded_weapons` | optional | always (GM rules) | A3 |
| `stunning_forego_save` | optional | always (caller) | C1 |
| `target_forego_save` | optional | always (caller) | C1 |
| `target_is_charmer` | required | always (GM rules) | A3 |
| `target_save_ability` | optional | always (GM rules) | A3 |
| `unarmed_damage_type` | optional | always (caller) | C1 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `use_stunning_strike` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `resolve_unarmed_strike`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_can_see_target` | required | always (GM rules) | A3 |
| `advantage` | optional | always (GM rules) | A3 |
| `attack_ability` | optional | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `distance` | required | theatre of the mind only | S2 |
| `effect` | required | always (GM rules) | A3 |
| `fear_source_in_sight` | required | always (GM rules) | A3 |
| `hand_free` | optional | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `minor_elementals_damage_type` | optional | always (caller) | C1 |
| `other_wielded_weapons` | optional | always (GM rules) | A3 |
| `request_after_hit_smite` | optional | always (caller) | C1 |
| `stunning_forego_save` | optional | always (caller) | C1 |
| `target_can_see_actor` | required | always (GM rules) | A3 |
| `target_forego_save` | optional | always (caller) | C1 |
| `target_is_charmer` | required | derived when saved | R3 |
| `target_save_ability` | optional | always (GM rules) | A3 |
| `target_state` | required | always (caller) | C2 |
| `unarmed_damage_type` | optional | always (caller) | C1 |
| `use_altered_natural_weapon` | optional | always (caller) | C1 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `use_stunning_strike` | optional | always (caller) | C1 |
| `witness_state_ids` | optional | theatre of the mind only | S3 |

3 more filled by the host and never shown to the model.

### `restore_srd_resource`

| Input | Today | After | Why |
|---|---|---|---|
| `amount` | required | always (caller) | C1 |
| `hit_die_class` | optional | always (caller) | C1 |
| `resource` | required | always (caller) | C1 |
| `target` | required | always (caller) | C2 |

### `search_srd_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `advantage` | required | always (GM rules) | A3 |
| `circumstantial_modifier` | required | always (GM rules) | A3 |
| `disadvantage` | required | always (GM rules) | A3 |
| `finding_target` | optional | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `skill` | required | always (caller) | C1 |
| `target_number` | required | always (GM rules) | A3 |
| `target_state` | optional | always (caller) | C2 |

4 more filled by the host and never shown to the model.

### `set_srd_illumination_cover`

| Input | Today | After | Why |
|---|---|---|---|
| `covered` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (caller) | C1 |
| `object_id` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `set_srd_respiration`

| Input | Today | After | Why |
|---|---|---|---|
| `choking` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (caller) | C1 |
| `medium` | required | always (caller) | C1 |
| `target_character` | optional | always (caller) | C2 |
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `set_srd_rest_activity`

| Input | Today | After | Why |
|---|---|---|---|
| `activity` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (caller) | C1 |
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `shake_srd_sleeping_creature`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `target_distance` | required | theatre of the mind only | S2 |
| `target_state` | required | always (caller) | C2 |

2 more filled by the host and never shown to the model.

### `speak_srd_truth_zone`

| Input | Today | After | Why |
|---|---|---|---|
| `statement` | required | always (caller) | C1 |
| `statement_kind` | required | always (caller) | C1 |
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `spend_combat_movement`

| Input | Today | After | Why |
|---|---|---|---|
| `difficult_terrain` | required | always (GM rules) | A3 |
| `distance` | required | always (GM rules) | A3 |
| `end_in_air` | optional | always (GM rules) | A3 |
| `fear_source_in_sight` | optional | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `lasting_state` | optional | always (caller) | C2 |
| `movement_kind` | optional | always (caller) | C1 |
| `running_start` | optional | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `spend_srd_bonus_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C2 |
| `bonus_action` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `spend_srd_reaction`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C2 |
| `reaction` | required | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `spend_srd_resource`

| Input | Today | After | Why |
|---|---|---|---|
| `amount` | required | always (caller) | C1 |
| `hit_die_class` | optional | always (caller) | C1 |
| `resource` | required | always (caller) | C1 |
| `target` | required | always (caller) | C2 |

### `stabilize_character`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | optional | always (caller) | C2 |
| `advantage` | optional | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `medicine_modifier` | required | derived when saved | R4 |
| `target` | required | always (caller) | C2 |

2 more filled by the host and never shown to the model.

### `stabilize_srd_creature`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `advantage` | optional | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `medicine_modifier` | required | derived when saved | R4 |
| `target` | required | always (caller) | C2 |

### `start_combat_encounter_entities`

| Input | Today | After | Why |
|---|---|---|---|
| `combat_scenes` | optional | always (GM rules) | A3 |
| `first_actor` | required | always (caller) | C2 |
| `first_surprised` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `second_actor` | required | always (caller) | C2 |
| `second_surprised` | required | always (caller) | C1 |
| `tie_winner` | required | always (caller) | C1 |
| `uncanny_metabolism_users` | optional | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `start_group_combat_encounter`

| Input | Today | After | Why |
|---|---|---|---|
| `combat_scenes` | optional | always (GM rules) | A3 |
| `combatants` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `uncanny_metabolism_users` | optional | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `study_srd_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `advantage` | required | always (GM rules) | A3 |
| `circumstantial_modifier` | required | always (GM rules) | A3 |
| `disadvantage` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `skill` | required | always (caller) | C1 |
| `target_number` | required | always (GM rules) | A3 |

4 more filled by the host and never shown to the model.

### `take_disengage_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `take_dodge_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `actor_state` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |

2 more filled by the host and never shown to the model.

### `take_srd_otherworldly_steed_action`

| Input | Today | After | Why |
|---|---|---|---|
| `action` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `steed_state` | required | always (caller) | C2 |

### `take_srd_short_rest_hit_die`

| Input | Today | After | Why |
|---|---|---|---|
| `hit_die_class` | optional | always (caller) | C1 |
| `target_state` | required | always (caller) | C2 |

### `transfer_srd_attack_mark`

| Input | Today | After | Why |
|---|---|---|---|
| `caster_state` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `source_id` | required | always (caller) | C1 |
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `traverse_srd_tree_stride`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `destination` | required | always (caller) | C1 |
| `destination_subject` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `origin_subject` | required | always (caller) | C1 |

2 more filled by the host and never shown to the model.

### `trigger_opportunity_attack`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_can_see_target` | required | always (GM rules) | A3 |
| `attack_ability` | optional | always (GM rules) | A3 |
| `attack_distance` | required | always (GM rules) | A3 |
| `attack_modifier` | optional | always (GM rules) | A3 |
| `damage_dice_count` | optional | always (GM rules) | A3 |
| `damage_die_size` | optional | always (GM rules) | A3 |
| `damage_modifier` | optional | always (GM rules) | A3 |
| `damage_type` | optional | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `mounted` | optional | derived when saved | R1 |
| `other_wielded_weapons` | optional | always (GM rules) | A3 |
| `reactor_state` | required | always (caller) | C2 |
| `target_can_see_actor` | required | always (GM rules) | A3 |
| `use_martial_arts_die` | optional | always (caller) | C1 |
| `weapon` | optional | always (caller) | C1 |
| `wielding_two_handed` | optional | always (GM rules) | A3 |
| `witness_state_ids` | optional | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `unbound_d20_test`

| Input | Today | After | Why |
|---|---|---|---|
| `ability_modifier` | required | always (caller) | C1 |
| `advantage` | optional | always (GM rules) | A3 |
| `circumstantial_modifier` | required | always (GM rules) | A3 |
| `disadvantage` | optional | always (GM rules) | A3 |
| `forego_save` | optional | always (caller) | C1 |
| `kind` | required | always (GM rules) | A3 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `proficiency_bonus` | required | always (caller) | C1 |
| `proficiency_factor` | required | always (GM rules) | A3 |
| `target_number` | required | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `update_srd_carried_inventory`

| Input | Today | After | Why |
|---|---|---|---|
| `updates` | required | always (caller) | C1 |

### `use_monk_focus_action`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `companion` | optional | always (caller) | C1 |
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

### `use_srd_bardic_inspiration`

| Input | Today | After | Why |
|---|---|---|---|
| `actor` | required | always (caller) | C2 |
| `ally_can_see_or_hear_bard` | required | theatre of the mind only | S1 |
| `ally_distance` | required | theatre of the mind only | S2 |
| `ally_state` | required | always (caller) | C2 |

3 more filled by the host and never shown to the model.

### `use_srd_dragon_breath`

| Input | Today | After | Why |
|---|---|---|---|
| `breath_apex` | optional | always (caller) | C1 |
| `breath_direction` | optional | always (caller) | C1 |
| `breath_include_origin` | optional | always (caller) | C1 |
| `breather_state` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |

1 more filled by the host and never shown to the model.

### `use_srd_native_mummy_glare`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `target_state` | required | always (caller) | C2 |
| `use_multiattack` | optional | always (caller) | C1 |

1 more filled by the host and never shown to the model.

### `use_srd_native_wight_life_drain`

| Input | Today | After | Why |
|---|---|---|---|
| `actor_state` | required | always (caller) | C2 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `target_state` | required | always (caller) | C2 |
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
| `established_same_plane` | optional | always (GM rules) | A3 |
| `established_target_distance` | optional | always (GM rules) | A3 |
| `established_target_visible` | optional | always (GM rules) | A3 |
| `steed_state` | required | always (caller) | C2 |
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `use_srd_steed_fey_step`

| Input | Today | After | Why |
|---|---|---|---|
| `destination` | optional | always (caller) | C1 |
| `established_destination` | optional | always (GM rules) | A3 |
| `established_distance` | optional | always (GM rules) | A3 |
| `established_environment_source_ids` | optional | always (GM rules) | A3 |
| `established_plane` | optional | always (GM rules) | A3 |
| `established_same_plane` | optional | always (GM rules) | A3 |
| `established_space_unoccupied` | optional | always (GM rules) | A3 |
| `steed_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `use_srd_steed_healing_touch`

| Input | Today | After | Why |
|---|---|---|---|
| `established_same_plane` | optional | always (GM rules) | A3 |
| `established_target_distance` | optional | always (GM rules) | A3 |
| `steed_state` | required | always (caller) | C2 |
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

### `violate_srd_geas`

| Input | Today | After | Why |
|---|---|---|---|
| `action_evidence` | required | always (GM rules) | A3 |
| `directly_counter` | required | always (caller) | C1 |
| `known_spell_effect` | optional | always (GM rules) | A3 |
| `source_id` | required | always (caller) | C1 |
| `target_state` | required | always (caller) | C2 |

1 more filled by the host and never shown to the model.

## Spell inputs

### `begin_srd_spell_action`: each spell's own inputs

| Spell | theatre of the mind only | derived when saved | always (caller) | always (GM rules) |
|---|---|---|---|---|
| acid_arrow | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | `material_component_available` (A3) |
| acid_splash | `witness_state_ids` (S3) | – | `environment_origin` (C1), `known_area` (C1), `thunderwave_unsecured_objects` (C1) | – |
| aid | – | – | – | `material_component_available` (A3) |
| alter_self | – | – | `all_targets_willing` (C1), `target_willing` (C1), `transformation_appearance` (C1), `transformation_form` (C1), `transformation_forms` (C1), `transformation_option` (C1), `transformation_same_basic_shape` (C1) | `transformation_accept_temporary_hp` (A3), `transformation_equipment` (A3), `transformation_same_size` (A3), `transformation_seen_before` (A3) |
| arcane_eye | `information_lighting` (S6) | – | `information_kind` (C1), `information_position` (C1), `information_sense` (C1), `information_subject` (C1) | `material_component_available` (A3) |
| aura_of_life | – | – | – | – |
| bane | – | – | – | `material_component_available` (A3) |
| beacon_of_hope | – | – | `all_targets_willing` (C1), `calm_indifference_targets` (C1), `target_willing` (C1) | `actor_spell_weapon` (A3), `all_targets_in_area` (A3), `calm_allies` (A3), `calm_indifferent_toward` (A3) |
| befuddlement | `witness_state_ids` (S3) | – | – | `material_component_available` (A3) |
| bless | – | – | – | `material_component_available` (A3) |
| blight | `witness_state_ids` (S3) | – | – | – |
| blindness_deafness | – | – | – | – |
| blur | – | – | `all_targets_willing` (C1), `target_willing` (C1) | – |
| burning_hands | `witness_state_ids` (S3) | – | `environment_origin` (C1), `instant_area_apex` (C1), `instant_area_direction` (C1), `instant_area_include_origin` (C1), `known_area` (C1), `thunderwave_unsecured_objects` (C1) | – |
| chain_lightning | `witness_state_ids` (S3) | – | `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| charm_monster | – | – | – | `caster_allies` (A3), `fighting_caster_targets` (A3) |
| chill_touch | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| chromatic_orb | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | `material_component_available` (A3) |
| circle_of_death | `witness_state_ids` (S3) | – | `environment_origin` (C1), `known_area` (C1), `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| cloud_of_daggers | – | – | `environment_origin` (C1), `known_area` (C1) | – |
| command | – | – | `activity_words` (C1), `command` (C1), `geas_command` (C1) | `caster_allies` (A3) |
| commune | – | – | `all_targets_willing` (C1), `message_words` (C1) | `material_component_available` (A3) |
| cone_of_cold | `witness_state_ids` (S3) | – | `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| contact_other_plane | – | – | `all_targets_willing` (C1), `message_words` (C1) | `spellbook_readable` (A3) |
| counterspell | – | – | `reaction_trigger_id` (C1) | – |
| cure_wounds | – | – | – | – |
| darkvision | – | – | `all_targets_willing` (C1), `target_willing` (C1) | `material_component_available` (A3) |
| daylight | – | – | `illumination_color` (C1), `illumination_object` (C1), `illumination_position` (C1) | – |
| death_ward | – | – | – | – |
| disintegrate | `witness_state_ids` (S3) | – | `disintegrate_source_id` (C1), `disintegrate_source_kind` (C1) | `material_component_available` (A3) |
| dispel_magic | – | – | `recovery_choice` (C1), `recovery_effect` (C1), `recovery_item` (C1), `recovery_position` (C1), `recovery_source_id` (C1), `recovery_surface` (C1) | – |
| dissonant_whispers | `witness_state_ids` (S3) | – | – | – |
| divine_smite | – | – | `rider_pending_action_id` (C1) | – |
| dragons_breath | – | – | `selected_damage_type` (C1), `target_willing` (C1) | `material_component_available` (A3) |
| eldritch_blast | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C1), `minor_elementals_damage_type` (C1), `object_target_id` (C1) | – |
| enhance_ability | – | – | `all_targets_willing` (C1) | `material_component_available` (A3) |
| etherealness | – | – | `all_targets_willing` (C1) | – |
| false_life | – | – | – | `material_component_available` (A3) |
| fear | – | – | `environment_origin` (C1), `instant_area_apex` (C1), `instant_area_direction` (C1), `instant_area_include_origin` (C1), `known_area` (C1) | `fighting_caster_targets` (A3), `material_component_available` (A3), `sleepless_targets` (A3) |
| find_steed | `created_actor_lighting` (S6) | – | `created_actor_height` (C1), `created_actor_position` (C1), `created_creature_type` (C1), `created_individual_id` (C1) | `return_created_individual` (A3) |
| finger_of_death | `witness_state_ids` (S3) | – | – | – |
| fire_bolt | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C1), `minor_elementals_damage_type` (C1), `object_target_id` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | `fire_bolt_object_facts` (A3) |
| fire_shield | – | – | `actor_spell_choice` (C1), `calm_indifference_targets` (C1) | `actor_spell_weapon` (A3), `actor_spell_weapon_hand` (A3), `all_targets_in_area` (A3), `calm_allies` (A3), `calm_indifferent_toward` (A3), `material_component_available` (A3) |
| fire_storm | `witness_state_ids` (S3) | – | `fire_storm_cubes` (C1), `known_area` (C1), `thunderwave_unsecured_objects` (C1) | – |
| fireball | `witness_state_ids` (S3) | – | `environment_origin` (C1), `known_area` (C1), `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| flame_strike | `witness_state_ids` (S3) | – | `environment_origin` (C1), `ice_storm_ground_zone_ids` (C1), `known_area` (C1) | `material_component_available` (A3) |
| fly | – | – | `all_targets_willing` (C1), `target_willing` (C1) | `material_component_available` (A3) |
| fog_cloud | – | – | `environment_origin` (C1), `known_area` (C1) | – |
| foresight | – | – | `all_targets_willing` (C1), `calm_indifference_targets` (C1), `target_willing` (C1) | `actor_spell_weapon` (A3), `all_targets_in_area` (A3), `calm_allies` (A3), `calm_indifferent_toward` (A3), `material_component_available` (A3) |
| freedom_of_movement | – | – | `all_targets_willing` (C1), `calm_indifference_targets` (C1), `target_willing` (C1) | `actor_spell_weapon` (A3), `all_targets_in_area` (A3), `calm_allies` (A3), `calm_indifferent_toward` (A3), `material_component_available` (A3) |
| freezing_sphere | `witness_state_ids` (S3) | – | `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| geas | – | – | `activity_words` (C1), `command` (C1), `geas_command` (C1) | `caster_allies` (A3), `geas_suicidal` (A3) |
| greater_restoration | – | – | `recovery_choice` (C1), `recovery_effect` (C1), `recovery_item` (C1), `recovery_position` (C1), `recovery_source_id` (C1), `recovery_surface` (C1) | `material_component_available` (A3) |
| guardian_of_faith | `created_actor_lighting` (S6) | – | `created_actor_height` (C1), `created_actor_position` (C1), `force_id` (C1) | – |
| guidance | – | – | `selected_skill` (C1), `target_willing` (C1) | – |
| guiding_bolt | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| harm | `witness_state_ids` (S3) | – | – | – |
| heal | – | – | `selected_restoration_condition` (C1) | – |
| healing_word | – | – | – | – |
| hex | – | – | – | `material_component_available` (A3), `rider_ability` (A3) |
| hold_monster | – | – | – | `material_component_available` (A3) |
| hold_person | – | – | – | `material_component_available` (A3) |
| hunter_s_mark | – | – | – | `rider_ability` (A3) |
| hunters_mark | – | – | – | `rider_ability` (A3) |
| ice_knife | `target_can_see_caster` (S1) | – | – | `material_component_available` (A3) |
| ice_storm | `witness_state_ids` (S3) | – | `environment_origin` (C1), `ice_storm_ground_zone_ids` (C1), `known_area` (C1) | `material_component_available` (A3) |
| inflict_wounds | `witness_state_ids` (S3) | – | – | – |
| insect_plague | – | – | `environment_origin` (C1), `known_area` (C1) | `material_component_available` (A3) |
| legend_lore | – | – | `all_targets_willing` (C1), `divination_gm_answer` (C1), `divination_subject` (C1), `divination_subject_famous` (C1), `message_words` (C1) | `material_component_available` (A3) |
| lesser_restoration | – | – | `selected_restoration_condition` (C1) | – |
| light | – | – | `illumination_color` (C1), `illumination_combined` (C1), `illumination_object` (C1), `illumination_points` (C1), `illumination_position` (C1), `object_break_id` (C1) | – |
| lightning_bolt | `witness_state_ids` (S3) | – | `environment_origin` (C1), `instant_area_apex` (C1), `instant_area_direction` (C1), `instant_area_height` (C1), `instant_area_include_origin` (C1), `instant_area_up` (C1), `known_area` (C1), `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| longstrider | – | – | – | `material_component_available` (A3) |
| mage_armor | – | – | `all_targets_willing` (C1), `target_willing` (C1) | `material_component_available` (A3) |
| mage_armour | – | – | `all_targets_willing` (C1), `target_willing` (C1) | `material_component_available` (A3) |
| mage_hand | – | – | `utility_form_id` (C1), `utility_object_id` (C1), `utility_operation` (C1), `utility_output_id` (C1), `utility_point` (C1) | – |
| magic_missile | – | – | `attack_targets` (C1), `projectile_targets` (C1) | – |
| mass_cure_wounds | `caster_can_see_origin` (S1) | – | `environment_origin` (C1), `known_area` (C1) | – |
| mass_healing_word | – | – | – | – |
| mending | – | – | `object_break_id` (C1), `object_cells` (C1), `object_extent` (C1), `object_form` (C1), `object_materials` (C1), `object_mode` (C1), `object_point` (C1) | – |
| meteor_swarm | `witness_state_ids` (S3) | – | `ice_storm_ground_zone_ids` (C1) | – |
| misty_step | – | – | `all_targets_willing` (C1), `travel_companion_destination` (C1), `travel_destination` (C1), `travel_exploration_destinations` (C1) | – |
| poison_spray | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C1), `minor_elementals_damage_type` (C1), `object_target_id` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| polymorph | – | – | `all_targets_willing` (C1), `target_willing` (C1), `transformation_appearance` (C1), `transformation_form` (C1), `transformation_forms` (C1) | `material_component_available` (A3), `transformation_accept_temporary_hp` (A3), `transformation_equipment` (A3), `transformation_seen_before` (A3) |
| power_word_heal | – | – | `selected_restoration_condition` (C1) | – |
| power_word_kill | `witness_state_ids` (S3) | – | – | – |
| power_word_stun | – | – | – | – |
| protection_from_energy | – | – | `selected_damage_type` (C1), `target_willing` (C1) | – |
| protection_from_evil_and_good | – | – | `all_targets_willing` (C1), `target_willing` (C1) | `material_component_available` (A3) |
| ray_of_frost | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C1), `minor_elementals_damage_type` (C1), `object_target_id` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| ray_of_sickness | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| revivify | – | – | `recovery_choice` (C1), `recovery_effect` (C1), `recovery_item` (C1), `recovery_position` (C1), `recovery_source_id` (C1), `recovery_surface` (C1) | `material_component_available` (A3) |
| sacred_flame | `witness_state_ids` (S3) | – | `attack_targets` (C1), `object_target_id` (C1) | – |
| scorching_ray | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C1), `minor_elementals_damage_type` (C1) | – |
| shatter | `witness_state_ids` (S3) | – | `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| shield | – | – | `reaction_trigger_id` (C1) | – |
| shield_of_faith | – | – | – | `material_component_available` (A3) |
| shillelagh | – | – | `calm_indifference_targets` (C1) | `actor_spell_weapon` (A3), `actor_spell_weapon_hand` (A3), `all_targets_in_area` (A3), `calm_allies` (A3), `calm_indifferent_toward` (A3), `material_component_available` (A3) |
| shocking_grasp | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C1), `minor_elementals_damage_type` (C1), `object_target_id` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| sleep | – | – | `environment_origin` (C1), `instant_area_apex` (C1), `instant_area_direction` (C1), `instant_area_include_origin` (C1), `known_area` (C1) | `fighting_caster_targets` (A3), `material_component_available` (A3), `sleepless_targets` (A3) |
| sleet_storm | – | – | `environment_cylinder_face` (C1), `environment_origin` (C1), `known_area` (C1) | `material_component_available` (A3) |
| spare_the_dying | – | – | – | – |
| speak_with_animals | – | – | `information_kind` (C1), `information_sense` (C1), `information_subject` (C1) | – |
| starry_wisp | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| stinking_cloud | – | – | `environment_origin` (C1), `known_area` (C1) | `material_component_available` (A3) |
| stoneskin | – | – | `selected_damage_type` (C1), `target_willing` (C1) | `material_component_available` (A3) |
| suggestion | – | – | `activity_words` (C1), `command` (C1), `geas_command` (C1) | `activity_achievable` (A3), `activity_harmful` (A3), `caster_allies` (A3), `material_component_available` (A3) |
| summon_dragon | `created_actor_lighting` (S6) | – | `created_actor_height` (C1), `created_actor_position` (C1), `selected_damage_type` (C1), `summon_id` (C1) | `material_component_available` (A3) |
| sunburst | `caster_can_see_origin` (S1), `witness_state_ids` (S3) | – | `sunburst_origin` (C1), `sunburst_plane` (C1) | `material_component_available` (A3) |
| thaumaturgy | `minor_same_plane` (S7) | – | `minor_color` (C1), `minor_cube_face` (C1), `minor_description` (C1), `minor_earth_material` (C1), `minor_earth_mode` (C1), `minor_form_id` (C1), `minor_mode` (C1), `minor_object_id` (C1), `minor_operation` (C1), `minor_output_id` (C1), `minor_point` (C1), `minor_retire_source_id` (C1), `minor_scent` (C1), `minor_water_mode` (C1) | – |
| thunderwave | `witness_state_ids` (S3) | – | – | – |
| tree_stride | – | – | `all_targets_willing` (C1) | – |
| true_strike | – | – | `minor_elementals_damage_type` (C1), `true_strike_attack_mode` (C1), `true_strike_damage_choice` (C1), `true_strike_two_handed` (C1), `true_strike_weapon` (C1) | `material_component_available` (A3) |
| vicious_mockery | `witness_state_ids` (S3) | – | `attack_targets` (C1), `object_target_id` (C1) | – |
| vitriolic_sphere | `witness_state_ids` (S3) | – | `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| wall_of_fire | – | – | `environment_fire_ring_diameter` (C1), `environment_fire_wall_length` (C1), `environment_fire_wall_shape` (C1), `environment_fire_wall_side` (C1), `environment_origin` (C1), `environment_wall_axis` (C1) | `material_component_available` (A3) |
| wall_of_stone | – | – | `solid_wall_axis` (C1), `solid_wall_origin` (C1) | `material_component_available` (A3) |
| web | – | – | `environment_origin` (C1), `environment_web_anchor_ids` (C1), `environment_web_layer` (C1), `known_area` (C1) | `material_component_available` (A3) |
| zone_of_truth | – | – | `dialogue_position` (C1), `known_area` (C1) | – |

### `cast_spell_outside_combat`: each spell's own inputs

| Spell | theatre of the mind only | derived when saved | always (caller) | always (GM rules) |
|---|---|---|---|---|
| acid_arrow | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | `material_component_available` (A3) |
| acid_splash | `witness_state_ids` (S3) | – | `environment_origin` (C1), `thunderwave_unsecured_objects` (C1) | – |
| aid | – | – | – | `material_component_available` (A3) |
| alter_self | – | – | `all_targets_willing` (C1), `target_willing` (C1), `transformation_appearance` (C1), `transformation_form` (C1), `transformation_forms` (C1), `transformation_option` (C1), `transformation_same_basic_shape` (C1) | `transformation_accept_temporary_hp` (A3), `transformation_equipment` (A3), `transformation_same_size` (A3), `transformation_seen_before` (A3) |
| arcane_eye | `information_lighting` (S6) | – | `information_kind` (C1), `information_position` (C1), `information_sense` (C1), `information_subject` (C1) | `material_component_available` (A3) |
| aura_of_life | – | – | – | – |
| bane | – | – | – | `material_component_available` (A3) |
| beacon_of_hope | – | – | `all_targets_willing` (C1), `calm_indifference_targets` (C1), `target_willing` (C1) | `actor_spell_weapon` (A3), `all_targets_in_area` (A3), `calm_allies` (A3), `calm_indifferent_toward` (A3) |
| befuddlement | `witness_state_ids` (S3) | – | – | `material_component_available` (A3) |
| bless | – | – | – | `material_component_available` (A3) |
| blight | `witness_state_ids` (S3) | – | – | – |
| blindness_deafness | – | – | – | – |
| blur | – | – | `all_targets_willing` (C1), `target_willing` (C1) | – |
| burning_hands | `witness_state_ids` (S3) | – | `environment_origin` (C1), `instant_area_apex` (C1), `instant_area_direction` (C1), `instant_area_include_origin` (C1), `thunderwave_unsecured_objects` (C1) | – |
| chain_lightning | `witness_state_ids` (S3) | – | `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| charm_monster | – | – | – | `caster_allies` (A3), `fighting_caster_targets` (A3) |
| chill_touch | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| chromatic_orb | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | `material_component_available` (A3) |
| circle_of_death | `witness_state_ids` (S3) | – | `environment_origin` (C1), `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| cloud_of_daggers | – | – | `environment_origin` (C1), `known_area` (C1) | – |
| command | – | – | `activity_words` (C1), `command` (C1), `geas_command` (C1) | `caster_allies` (A3) |
| commune | – | – | `all_targets_willing` (C1), `message_words` (C1) | `material_component_available` (A3) |
| cone_of_cold | `witness_state_ids` (S3) | – | `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| contact_other_plane | – | – | `all_targets_willing` (C1), `divination_contact_target` (C1), `message_words` (C1) | `spellbook_readable` (A3) |
| counterspell | – | – | `reaction_trigger_id` (C1) | – |
| cure_wounds | – | – | – | – |
| darkvision | – | – | `all_targets_willing` (C1), `target_willing` (C1) | `material_component_available` (A3) |
| daylight | – | – | `illumination_color` (C1), `illumination_object` (C1), `illumination_position` (C1) | – |
| death_ward | – | – | – | – |
| disintegrate | `witness_state_ids` (S3) | – | `disintegrate_source_id` (C1), `disintegrate_source_kind` (C1) | `material_component_available` (A3) |
| dispel_magic | – | – | `recovery_choice` (C1), `recovery_effect` (C1), `recovery_item` (C1), `recovery_position` (C1), `recovery_source_id` (C1), `recovery_surface` (C1) | – |
| dissonant_whispers | `witness_state_ids` (S3) | – | – | – |
| divine_smite | – | – | `rider_pending_action_id` (C1) | – |
| dragons_breath | – | – | `selected_damage_type` (C1), `target_willing` (C1) | `material_component_available` (A3) |
| eldritch_blast | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C1), `minor_elementals_damage_type` (C1), `object_target_id` (C1) | – |
| enhance_ability | – | – | `all_targets_willing` (C1) | `material_component_available` (A3) |
| etherealness | – | – | `all_targets_willing` (C1) | – |
| false_life | – | – | – | `material_component_available` (A3) |
| fear | – | – | `environment_origin` (C1), `instant_area_apex` (C1), `instant_area_direction` (C1), `instant_area_include_origin` (C1) | `fighting_caster_targets` (A3), `material_component_available` (A3), `sleepless_targets` (A3) |
| find_steed | `created_actor_lighting` (S6) | – | `created_actor_height` (C1), `created_actor_position` (C1), `created_creature_type` (C1), `created_individual_id` (C1) | `return_created_individual` (A3) |
| finger_of_death | `witness_state_ids` (S3) | – | – | – |
| fire_bolt | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C1), `minor_elementals_damage_type` (C1), `object_target_id` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | `fire_bolt_object_facts` (A3) |
| fire_shield | – | – | `actor_spell_choice` (C1), `calm_indifference_targets` (C1) | `actor_spell_weapon` (A3), `actor_spell_weapon_hand` (A3), `all_targets_in_area` (A3), `calm_allies` (A3), `calm_indifferent_toward` (A3), `material_component_available` (A3) |
| fire_storm | `witness_state_ids` (S3) | – | `fire_storm_cubes` (C1), `thunderwave_unsecured_objects` (C1) | – |
| fireball | `witness_state_ids` (S3) | – | `environment_origin` (C1), `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| flame_strike | `witness_state_ids` (S3) | – | `environment_origin` (C1), `ice_storm_ground_zone_ids` (C1) | `material_component_available` (A3) |
| fly | – | – | `all_targets_willing` (C1), `target_willing` (C1) | `material_component_available` (A3) |
| fog_cloud | – | – | `environment_origin` (C1), `known_area` (C1) | – |
| foresight | – | – | `all_targets_willing` (C1), `calm_indifference_targets` (C1), `target_willing` (C1) | `actor_spell_weapon` (A3), `all_targets_in_area` (A3), `calm_allies` (A3), `calm_indifferent_toward` (A3), `material_component_available` (A3) |
| freedom_of_movement | – | – | `all_targets_willing` (C1), `calm_indifference_targets` (C1), `target_willing` (C1) | `actor_spell_weapon` (A3), `all_targets_in_area` (A3), `calm_allies` (A3), `calm_indifferent_toward` (A3), `material_component_available` (A3) |
| freezing_sphere | `witness_state_ids` (S3) | – | `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| geas | – | – | `activity_words` (C1), `command` (C1), `geas_command` (C1) | `caster_allies` (A3), `geas_suicidal` (A3) |
| greater_restoration | – | – | `recovery_choice` (C1), `recovery_effect` (C1), `recovery_item` (C1), `recovery_position` (C1), `recovery_source_id` (C1), `recovery_surface` (C1) | `material_component_available` (A3) |
| guardian_of_faith | `created_actor_lighting` (S6) | – | `created_actor_height` (C1), `created_actor_position` (C1), `force_id` (C1) | – |
| guidance | – | – | `selected_skill` (C1), `target_willing` (C1) | – |
| guiding_bolt | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| harm | `witness_state_ids` (S3) | – | – | – |
| heal | – | – | `selected_restoration_condition` (C1) | – |
| healing_word | – | – | – | – |
| hex | – | – | – | `material_component_available` (A3), `rider_ability` (A3) |
| hold_monster | – | – | – | `material_component_available` (A3) |
| hold_person | – | – | – | `material_component_available` (A3) |
| hunter_s_mark | – | – | – | `rider_ability` (A3) |
| hunters_mark | – | – | – | `rider_ability` (A3) |
| ice_knife | `target_can_see_caster` (S1) | – | – | `material_component_available` (A3) |
| ice_storm | `witness_state_ids` (S3) | – | `environment_origin` (C1), `ice_storm_ground_zone_ids` (C1) | `material_component_available` (A3) |
| inflict_wounds | `witness_state_ids` (S3) | – | – | – |
| insect_plague | – | – | `environment_origin` (C1), `known_area` (C1) | `material_component_available` (A3) |
| legend_lore | – | – | `all_targets_willing` (C1), `divination_gm_answer` (C1), `divination_subject` (C1), `divination_subject_famous` (C1), `message_words` (C1) | `material_component_available` (A3) |
| lesser_restoration | – | – | `selected_restoration_condition` (C1) | – |
| light | – | – | `illumination_color` (C1), `illumination_combined` (C1), `illumination_object` (C1), `illumination_points` (C1), `illumination_position` (C1), `object_break_id` (C1) | – |
| lightning_bolt | `witness_state_ids` (S3) | – | `environment_origin` (C1), `instant_area_apex` (C1), `instant_area_direction` (C1), `instant_area_height` (C1), `instant_area_include_origin` (C1), `instant_area_up` (C1), `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| longstrider | – | – | – | `material_component_available` (A3) |
| mage_armor | – | – | `all_targets_willing` (C1), `target_willing` (C1) | `material_component_available` (A3) |
| mage_armour | – | – | `all_targets_willing` (C1), `target_willing` (C1) | `material_component_available` (A3) |
| mage_hand | – | – | `utility_form_id` (C1), `utility_object_id` (C1), `utility_operation` (C1), `utility_output_id` (C1), `utility_point` (C1) | – |
| magic_missile | – | – | `projectile_targets` (C1) | – |
| mass_cure_wounds | `caster_can_see_origin` (S1) | – | `environment_origin` (C1) | – |
| mass_healing_word | – | – | – | – |
| mending | – | – | `object_break_id` (C1), `object_cells` (C1), `object_extent` (C1), `object_form` (C1), `object_materials` (C1), `object_mode` (C1), `object_point` (C1) | – |
| meteor_swarm | `witness_state_ids` (S3) | – | `ice_storm_ground_zone_ids` (C1) | – |
| misty_step | – | – | `all_targets_willing` (C1), `travel_companion_destination` (C1), `travel_destination` (C1), `travel_exploration_destinations` (C1) | – |
| poison_spray | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C1), `minor_elementals_damage_type` (C1), `object_target_id` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| polymorph | – | – | `all_targets_willing` (C1), `target_willing` (C1), `transformation_appearance` (C1), `transformation_form` (C1), `transformation_forms` (C1) | `material_component_available` (A3), `transformation_accept_temporary_hp` (A3), `transformation_equipment` (A3), `transformation_seen_before` (A3) |
| power_word_heal | – | – | `selected_restoration_condition` (C1) | – |
| power_word_kill | `witness_state_ids` (S3) | – | – | – |
| power_word_stun | – | – | – | – |
| protection_from_energy | – | – | `selected_damage_type` (C1), `target_willing` (C1) | – |
| protection_from_evil_and_good | – | – | `all_targets_willing` (C1), `target_willing` (C1) | `material_component_available` (A3) |
| ray_of_frost | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C1), `minor_elementals_damage_type` (C1), `object_target_id` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| ray_of_sickness | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| revivify | – | – | `recovery_choice` (C1), `recovery_effect` (C1), `recovery_item` (C1), `recovery_position` (C1), `recovery_source_id` (C1), `recovery_surface` (C1) | `material_component_available` (A3) |
| sacred_flame | `witness_state_ids` (S3) | – | `attack_targets` (C1), `object_target_id` (C1) | – |
| scorching_ray | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C1), `minor_elementals_damage_type` (C1) | – |
| shatter | `witness_state_ids` (S3) | – | `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| shield | – | – | `reaction_trigger_id` (C1) | – |
| shield_of_faith | – | – | – | `material_component_available` (A3) |
| shillelagh | – | – | `calm_indifference_targets` (C1) | `actor_spell_weapon` (A3), `actor_spell_weapon_hand` (A3), `all_targets_in_area` (A3), `calm_allies` (A3), `calm_indifferent_toward` (A3), `material_component_available` (A3) |
| shocking_grasp | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `attack_targets` (C1), `minor_elementals_damage_type` (C1), `object_target_id` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| sleep | – | – | `environment_origin` (C1), `instant_area_apex` (C1), `instant_area_direction` (C1), `instant_area_include_origin` (C1) | `fighting_caster_targets` (A3), `material_component_available` (A3), `sleepless_targets` (A3) |
| sleet_storm | – | – | `environment_cylinder_face` (C1), `environment_origin` (C1), `known_area` (C1) | `material_component_available` (A3) |
| spare_the_dying | – | – | – | – |
| speak_with_animals | – | – | `information_kind` (C1), `information_sense` (C1), `information_subject` (C1) | – |
| starry_wisp | `target_can_see_caster` (S1), `witness_state_ids` (S3) | – | `minor_elementals_damage_type` (C1), `selected_damage_type` (C1), `sorcerous_burst_extra_dice` (C1), `sorcerous_burst_extra_dice_limit` (C1) | – |
| stinking_cloud | – | – | `environment_origin` (C1), `known_area` (C1) | `material_component_available` (A3) |
| stoneskin | – | – | `selected_damage_type` (C1), `target_willing` (C1) | `material_component_available` (A3) |
| suggestion | – | – | `activity_words` (C1), `command` (C1), `geas_command` (C1) | `activity_achievable` (A3), `activity_harmful` (A3), `caster_allies` (A3), `material_component_available` (A3) |
| summon_dragon | `created_actor_lighting` (S6) | – | `created_actor_height` (C1), `created_actor_position` (C1), `selected_damage_type` (C1), `summon_id` (C1) | `material_component_available` (A3) |
| sunburst | `caster_can_see_origin` (S1), `witness_state_ids` (S3) | – | `sunburst_origin` (C1), `sunburst_plane` (C1) | `material_component_available` (A3) |
| thaumaturgy | `minor_same_plane` (S7) | – | `minor_color` (C1), `minor_cube_face` (C1), `minor_description` (C1), `minor_earth_material` (C1), `minor_earth_mode` (C1), `minor_form_id` (C1), `minor_mode` (C1), `minor_object_id` (C1), `minor_operation` (C1), `minor_output_id` (C1), `minor_point` (C1), `minor_retire_source_id` (C1), `minor_scent` (C1), `minor_water_mode` (C1) | – |
| thunderwave | `witness_state_ids` (S3) | – | – | – |
| tree_stride | – | – | `all_targets_willing` (C1) | – |
| true_strike | – | – | `minor_elementals_damage_type` (C1), `true_strike_attack_mode` (C1), `true_strike_damage_choice` (C1), `true_strike_two_handed` (C1), `true_strike_weapon` (C1) | `material_component_available` (A3) |
| vicious_mockery | `witness_state_ids` (S3) | – | `attack_targets` (C1), `object_target_id` (C1) | – |
| vitriolic_sphere | `witness_state_ids` (S3) | – | `thunderwave_unsecured_objects` (C1) | `material_component_available` (A3) |
| wall_of_fire | – | – | `environment_fire_ring_diameter` (C1), `environment_fire_wall_length` (C1), `environment_fire_wall_shape` (C1), `environment_fire_wall_side` (C1), `environment_origin` (C1), `environment_wall_axis` (C1) | `material_component_available` (A3) |
| wall_of_stone | – | – | `solid_wall_axis` (C1), `solid_wall_origin` (C1) | `material_component_available` (A3) |
| web | – | – | `environment_origin` (C1), `environment_web_anchor_ids` (C1), `environment_web_layer` (C1), `known_area` (C1) | `material_component_available` (A3) |
| zone_of_truth | – | – | `dialogue_position` (C1), `known_area` (C1) | – |

## Reasons

| Id | Reason |
|---|---|
| A3 | A fact about the fiction that Sylvia does not model; the GM adjudicates it. |
| C1 | A game-level choice the caller makes (what, where, how, which option). |
| C2 | Names a saved creature or object: who acts, who is targeted, what the call is about. |
| R1 | Saved on the acting creature (a mount); asked only when nothing is saved. |
| R3 | A recorded relationship (who charmed whom); asked only when nothing is recorded. |
| R4 | A creature statistic saved on the character or prepared creature. |
| S1 | Sight or hearing between saved bodies: light, blindness, invisibility and obscurement are saved. |
| S2 | A distance between saved bodies or points, measured from the map. |
| S3 | Who can perceive the event, from the map and saved senses. |
| S4 | Line of effect or a route through saved geometry, measured from the map. |
| S5 | Reach or touch between saved bodies, measured from the map. |
| S6 | The light at a point, from the map's lit zones and saved light sources. |
| S7 | Whether a point is on a creature's plane, from the map's zones. |
| S8 | Whether a created creature's space is free, from saved bodies and geometry. |
| S9 | Cover from saved walls, objects and bodies, measured from the map. |
