# A creature has one name in the Encounter list, on the map and in the queue

- Part: Playing
- Why: the map named an enemy by the label the Game Master gave its body, the Encounter list by its saved
  name, and after the fight the queue by an internal id put into words, so one enemy could have three names.
- Test: `tests/frontend_creature_names.test.cjs`.

Party members and creatures in the turn order now go by their saved name everywhere on the page. The map's
own label stays for a creature the panels don't list, whose saved name the player may not know yet, and
where two enemies share a saved name and only the label tells them apart; the list and the queue then use
that label too. After a fight the queue keeps the name its target had on the map.

The name comes from one place, `src-tauri/frontend/creature-names.js`.
