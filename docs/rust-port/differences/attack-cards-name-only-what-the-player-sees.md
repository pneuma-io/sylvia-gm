# An attack's card says only what the player can see

- Part: Rulesets, packages and other content
- Why: the card of an attack named a creature that wasn't on the player's map, and gave its roll, its Armor
  Class or the Hit Points it lost.
- Test: `an_unseen_creatures_bite_has_only_its_outcome_and_damage`,
  `an_unseen_creatures_opportunity_attack_has_only_its_outcome_and_damage`,
  `an_attack_on_an_unseen_target_says_nothing_of_it` and `an_attack_half_seen_between_others_has_no_card` in
  `crates/sylvia-owner/tests/srd_lite_scenarios/attack_cards.rs`

- An unseen creature attacks somebody on the player's side: "An unseen attacker", the outcome and the damage.
- Somebody on the player's side attacks a creature the player can't see: the target reads "An unseen target".
  The attacker's own roll and the damage stay. The target's name, Armor Class, Hit Points and saving throws
  are left out.
- Neither is on the player's side and one of them is unseen: no card.

The Game Master is told the rest each time. An attack where the player can see both is unchanged.
