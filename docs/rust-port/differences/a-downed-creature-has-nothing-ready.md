# A creature that is down has nothing ready

- Part: Playing
- Why: in a fight, Party, the character sheet and the map's strip said "Bonus ready" and "Reaction ready" of a
  character lying at 0 Hit Points, and "Action ready" on their turn. They can take none of them.
- Test: `tests/frontend_down_tags.test.cjs`.

While a creature is at 0 Hit Points, unconscious or dead, those tags are gone. They are back as soon as it is
up. The page asks what the Combat map asks for the mark on a downed creature
(`a-creature-that-is-down-shows-it-on-the-map.md`), so the two always agree.

Not changed: a stunned or paralysed creature that is still conscious keeps its tags.
