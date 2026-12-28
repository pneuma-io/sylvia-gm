# A Monk has buttons for Patient Defense and Step of the Wind

- Part: Playing
- Why: a Monk could only write that they used a Focus Point, and hope the Game Master ran the rule.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (the `monks_focus` plays of `plays/monk.json`).

A Monk of level 2 or higher has a button for each on the character sheet, open on their turn in a
fight. Pressing one asks how to use it: free, or for 1 Focus Point. Patient Defense is Disengage, and
Dodge too for the point. Step of the Wind is Dash, and for the point Disengage too, with jumps twice as
long that turn. The card shows what it gave and the Focus Points left. With none left only the free use
is offered.

The Game Master's own action does the same as before, by the same rule.
