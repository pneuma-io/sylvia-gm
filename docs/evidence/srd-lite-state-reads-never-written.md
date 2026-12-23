# SRD Lite: state the tools read and nothing writes

The state declarations (`state_kinds` in `rulesets/srd-lite/runtime/ruleset.yaml`) list every field SRD Lite's tools keep. None of them is read by some tool and written by none.

There were 81 such groups. 69 (191 fields) were upkeep for spells outside the catalogue (`definitions.spells`), or reads left behind, and went with the tools and branches that only they reached: batch commit `9aac2344` is the last one that holds them, with this file's row for each group. The other 12 (36 fields) were faults a player could meet, in a spell of the catalogue or in ordinary play. Their rules now read what play does record, or are gone where nothing can create what they read: batch commit `4a0b9665` is the last one that holds those, with their rows. Freezing Sphere's held globe and its ice are among them.

The Haste action's rules are in the data and tested, but nothing in the catalogue grants one. Thirteen tools take `use_haste_action`, one shared parameter (`param_use_haste_action`) kept from the Game Master with `model_hidden: true`. When a spell or item grants Haste, removing that line from the runtime, and its `x-sylvia-gm-model-hidden` from the thirteen inputs in `package-record.json`, offers it.

The groups are the "Read, never written" lists of `cargo xtask ruleset draft-state`. A field written whole, from a variable or as an object, counts as writing every field inside it, even where another tool sets it to null. A write to an element the tool picks as it runs counts for any named one. So a field inside a group some tool writes whole is not listed, though the draft doesn't see which fields that write holds.

Two steps work out a field's name as they run: True Polymorph's restore (`target_state.{_tp_restore_field}`) and `remove_srd_condition` (`timed_condition_unowned_{condition}`). Neither is a field of its own, so the declarations name neither, and neither counts here as writing any one field.

The ruleset check's `state_field_never_written` goes by the declarations, so it says nothing about the fields inside a group declared open (`{}`). Where the only writes to such a group set it to null, or write one field inside it, the group itself counts as written and gives no finding.

Three more groups are read and are written only by a spell outside the catalogue, so they aren't listed: `contingency_prepared`, `prayer_cast_targets` and `travel_exile_targets`.
