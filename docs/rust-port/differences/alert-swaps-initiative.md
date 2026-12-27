# A character with Alert can swap Initiative with an ally

- Part: Playing
- Why: a character could choose the Alert feat, and no rule read its second half.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (the `alert` plays of
  `plays/beside_the_book.json`).

As a fight with three or more creatures begins, the player of a character with Alert is asked whether
to keep the Initiative just rolled or swap it with an ally's. The question lists each ally with their
number. The Initiative card shows what each creature rolled, and then who it swapped with and the
number it goes by.

Nobody is asked when no ally can swap: an ally who is Incapacitated, dead or tied, or when the
character is Incapacitated. A companion the Game Master plays isn't asked about their own Alert; the
player's character can still swap with them.
