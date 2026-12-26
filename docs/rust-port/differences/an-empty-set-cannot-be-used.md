# An empty weapon set can't be used

- Part: Rulesets, packages and other content
- Why: "Use this set" could be pressed for a set with no main-hand weapon. It went into the queue, and the rules refused it only when the queue ran.
- Test: `srd_lite_scenarios` `a_set_that_holds_no_weapon_cannot_be_used`; `frontend_character_equipment` `An empty set says beside its button why it can't be used`

The button is off while the set holds no main-hand weapon, and the reason stands under it: "This set has no
main-hand weapon. Choose one and press Equip first." A weapon change that is already queued counts: behind an
Equip that puts a weapon in the set, the button can be pressed.
