# SRD Lite: state the tools read and nothing writes

The state declarations (`state_kinds` in `rulesets/srd-lite/runtime/ruleset.yaml`) list every field SRD Lite's tools keep. 36 of those fields, in 12 groups, are read by some tool and written by none. This table names, for each group, the spell whose tools read it and whether that spell is in SRD Lite's catalogue (`definitions.spells`).

- **Fault**: a spell in the catalogue, or ordinary play, reaches the read. A player can meet it.

Another 69 groups (191 fields) were upkeep for spells outside the catalogue, or reads left behind. They are gone, with the tools and branches that only they reached. The full spell suite is kept for after launch: batch commit `9aac2344` is the last one that holds that upkeep, with this file's row for each group.

The Haste action's rules are in the data and tested, but nothing in the catalogue grants one. Thirteen tools take `use_haste_action`, one shared parameter (`param_use_haste_action`) kept from the Game Master with `model_hidden: true`. When a spell or item grants Haste, removing that line from the runtime, and its `x-sylvia-gm-model-hidden` from the thirteen inputs in `package-record.json`, offers it.

The groups are the "Read, never written" lists of `cargo xtask ruleset draft-state`. A field written whole, from a variable or as an object, counts as writing every field inside it, even where another tool sets it to null. A write to an element the tool picks as it runs counts for any named one. So a field inside a group some tool writes whole is not listed, though the draft doesn't see which fields that write holds.

Two steps work out a field's name as they run: True Polymorph's restore (`target_state.{_tp_restore_field}`) and `remove_srd_condition` (`timed_condition_unowned_{condition}`). Neither is a field of its own, so the declarations name neither, and neither counts here as writing any one field.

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

| Verdict | Groups | Fields | Findings |
|---|---|---|---|
| fault | 12 | 36 | 29 |
| all | 12 | 36 | 29 |

Three more groups are read and are written only by a spell outside the catalogue, so they aren't listed: `contingency_prepared`, `prayer_cast_targets` and `travel_exile_targets`.

The check also finds two reads of the participant sheet's `languages`, which the sheet's schema doesn't declare (`derive_srd_control_character_facts`): a fault of the same sort, outside these groups.
