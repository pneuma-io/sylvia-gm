# A +1, +2 or +3 weapon counts by itself

- Part: Rulesets, packages and other content
- Why: in 0.4.2 a pack that holds "+1 longsword" holds a name no rule knows. It can't be equipped or attacked with, and
  its plus counts only if the Game Master adds it by hand.
- Test: the plays in `crates/sylvia-owner/tests/magic_items/plus_weapon.rs`.

A weapon handed over as "+1 longsword" or "Longsword +1" is now a longsword with that magic. The Inventory panel lists it
as *+1 Longsword* beside a plain one, it can be equipped, and its plus is on every attack roll and damage roll made with
it: from the map, by the Game Master, as an Opportunity Attack, thrown, in the off hand, or by a companion. The attack's
card says *Magic weapon: +1 Longsword*, and so does True Strike's. The Game Master is told to leave that plus out of the
modifier it sends, so a bonus from something else counts beside it. A corrected count sent under the magic name changes
how many magic ones the pack holds.

A pack from an older campaign is read the first time something in it changes hands or a weapon is equipped, and the
*Prepared weapons* card then names what it found, once. Any other name stays an ordinary item, as before. The spell Magic
Weapon is refused on a weapon that is already magic.
