# A Monk holding a weapon that isn't a Monk weapon loses Martial Arts

- Part: Playing
- Why: an Unarmed Strike took the weapons in hand from the call alone, so a call that left the Longsword
  out still gave the Martial Arts die and the free strike.
- Test: `srd_lite_scenarios` `plays_the_book::monk` (`longsword`) and `the_plays_beside_the_book_come_out`
  (`only-the-dagger-named`)

The weapons in the character's hands are read from the sheet, with any others the call names. With a
Longsword in hand the strike that asks for the Martial Arts die is refused, and so is the free strike as a
Bonus Action: "The free strike requires eligible Martial Arts equipment."
