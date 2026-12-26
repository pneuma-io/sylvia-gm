# Hex and Hunter's Mark add their die to every hit, and move after every kill

- Part: Rulesets, packages and other content
- Why: Only the attack the Game Master runs in two steps rolled the mark's die and noticed a marked creature at 0 Hit Points. The Attack button, the second light weapon, an Opportunity Attack, an Unarmed Strike, an attack in a changed form and every spell attack did neither.
- Test: `on_hit_damage`; `srd_lite_scenarios` `a_mark_adds_its_die_to_the_attack_button`, `a_mark_adds_its_die_to_each_beam_of_eldritch_blast`, `a_marks_line_says_what_the_creatures_defenses_left`, `a_mark_moves_after_its_casters_kill`, `a_mark_moves_after_a_companions_kill_or_an_area_spells`, `a_mark_moves_after_its_creature_drops_and_lives`

The die is rolled once for each hit, twice as many on a critical hit, and the result names it:
"Hex dice 4; 4 necrotic." The two-step attack uses the same words for a mark and for Divine Smite.
When the creature resists that damage, is immune or is vulnerable, the line says what was left: "Hex
dice 5; 5 necrotic, 2 after defenses."

A mark can move to a new creature on its caster's later turn once its target has dropped to 0 Hit
Points, whatever dropped it: the caster, a companion, another creature, an area spell or a fall. A
character who drops to 0 and lives counts too, as the spells say.
