# An enemy the player isn't shown is in no panel

- Part: Playing
- Why: the Combat map leaves out a creature the Game Master placed without showing it to the player, but the
  Encounter panel listed it by name with its Armor Class, Hit Points and place in the order, and the map and
  the activity line named it on its turn. An ambush was given away before it happened.
- Test: `crates/sylvia-app/tests/out_of_sight.rs` (what the page is sent, on a Ruleset made up for it),
  `tests/frontend_unseen_turn.test.cjs` (the words), and `tests/srd_lite_next_turn_waits.cjs`, which plays a
  fight with a wolf the map doesn't show.

Every panel the page is sent is now held to what the map shows. A creature whose body stands in the scene
without a public display is taken out of the Encounter panel, its order and its values, and its record out of
every other panel. Its place leaves no gap. A party member is always known.

On its turn nobody is named: the map and the Encounter panel say "Round 2", the order starts at the creature
whose turn the player sees next, a control says "It isn't your turn. Your actions return on your turn.", and
the activity line says "The GM is deciding what happens next…". Once the Game Master shows the creature, it is
there like any other.

The Game Master, the engine and the action queue read the panels whole, as before. A fight without a map, or
with a creature the map has no body for, is as it was.

Not changed here: the card that opens a fight still lists everybody in it. The page is still sent the results
of what an unseen creature does. A creature that hides after the player has seen it keeps its place on the map
and in the panels.
