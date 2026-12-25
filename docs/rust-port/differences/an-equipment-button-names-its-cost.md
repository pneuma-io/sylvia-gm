# An equipment button says when a change costs more than the free one

- Part: Playing
- Why: the Inventory panel said once, under all the buttons, what changing weapons costs, so a Ruleset whose cost depends on the change had no place to say it.
- Test: `frontend_character_equipment` `An equipment button says when its change is past the free ones`

A Ruleset's equipment policy may name the resource that pays for a free change (`changes_resource`) and the
words for one it no longer covers (`paid_change_note`). The Equip and "Use this set" buttons show those words
while the rules' check of that exact change says it would take something else. Outside a fight, where a turn's
counts aren't taken, they stay hidden. A Ruleset without them is unchanged.
