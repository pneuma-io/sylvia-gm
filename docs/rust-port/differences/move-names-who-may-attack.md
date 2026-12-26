# A move says who may attack you as you leave

- Part: Playing
- Why: walking out of an enemy's reach was previewed with the feet it takes and nothing else, so the Opportunity Attack came as a surprise.
- Test: `srd_lite_scenarios` `a_move_preview_names_the_enemies_whose_reach_it_leaves`

After choosing Move and a place, the preview names each enemy on the map that may make an Opportunity
Attack on the way: "Wolf and Worg may attack as you leave their reach". It asks the same rule the move
asks, on every stretch of the way, and says nothing after Disengage. A friend is never named.

It also names an enemy whose Reaction is spent, and one that can't see you, because the player isn't
told either. The move itself asks both, so such an enemy then does nothing.

The feet read in whole feet ("8 ft", before "7.96").
