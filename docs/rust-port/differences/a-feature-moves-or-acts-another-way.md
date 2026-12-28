# A feature gives a move, a quicker action or another ability

- Part: Playing
- Why: Tactical Shift, Remarkable Athlete's move, Cunning Strike's Withdraw, Instinctive Pounce, Primal Knowledge and
  Fast Hands were names on the character sheet that did nothing.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (their plays in `plays/fighter.json`,
  `plays/barbarian.json`, `plays/rogue.json` and `plays/beside_the_book.json`).

"Tactical Shift", "Remarkable Athlete" and "Withdraw" are buttons on the character sheet. Each is on after what gives
the move: Second Wind, a Critical Hit on the character's own turn, or a Sneak Attack with "Cunning Strike: Withdraw"
ready. The player chooses a spot on the map, and the character goes there, up to half their Speed. The move uses none
of the turn's own movement and provokes no Opportunity Attacks. It can be made until the turn ends.

A Barbarian of level 7 who enters a Rage on their turn has half their Speed more to move with. The card of the Rage
says how much.

From Barbarian level 3, Acrobatics, Intimidation, Perception, Stealth and Survival checks use Strength while the Rage
lasts, unless the usual ability is so much higher that it is still the better one. The card of the check names the
ability.

"Fast Hands" is a button for a Thief. It spends the Bonus Action, and one thing after it takes no Action that turn: a
check to pick a lock, disarm a trap or pick a pocket, a Healer's Kit, or a Shield put on or taken off. The next one
takes the Action as before. A check with a tool the character doesn't carry is refused.
