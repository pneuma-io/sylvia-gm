# False Life can be cast with the last spell slot

- Part: Playing
- Why: the slot was spent first, and the spell's own rule then asked for one that was left, so a caster's last
  slot of a level couldn't pay for False Life.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (`sorcerer.innate_sorcery/one-minute` in
  `plays/sorcerer.json`, whose second False Life takes the last slot).
