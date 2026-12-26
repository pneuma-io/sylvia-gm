# Point at an action, a condition, an item or a spell to read what it does

- Part: Playing
- Why: the map's buttons and spells, a creature's conditions and the pack were names alone.
- Test: `frontend_explanations.browser.cjs`, `frontend_explanations.test.cjs`.

Pointing at an action or a spell on the map, or moving to it with the keyboard, shows what it does beside it, after
the reason when it is off. A condition or an item can also be pressed, which keeps its text open
until it is pressed again, Escape is pressed or something else is; a finger shows an action's text
as it chooses it. The words are the Ruleset's (`explanations` and `spell_summaries` of its panels,
read in `explanations.js`): a thing it doesn't explain keeps its name and nothing else, as in a
campaign on older rules.

A spell's card says how it is cast, its range and how long it lasts before it is chosen (`spell_facts` of a panel):
on the character sheet, on the Combat map's small cards, among the spells to ask the GM for, and in the list a new
level offers.
