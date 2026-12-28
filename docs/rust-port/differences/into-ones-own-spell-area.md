# A caster can walk into her own spell's area

- Part: Rulesets, packages and other content
- Why: a move into an area the mover keeps up herself, such as her own Cloud of Daggers, failed with a rules error and couldn't be made at all.
- Test: `srd_lite_scenarios` `a_walk_or_jump_into_ones_own_spell_area_is_caught_by_it_once`

An area is kept under its caster's id. The rule for entering one read that id as the creature itself when
the caster was also the one who moved. It now reads it as the area's name, and the spell acts as it does on
anybody else.
