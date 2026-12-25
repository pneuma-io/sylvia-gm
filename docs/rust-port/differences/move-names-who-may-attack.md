# A move says who may attack you as you leave

- Part: Playing
- Why: walking out of an enemy's reach was previewed with the feet it takes and nothing else, so the Opportunity Attack came as a surprise.
- Test: `srd_lite_scenarios` `a_move_preview_names_the_enemies_whose_reach_it_leaves`

After choosing Move and a place, the preview names each enemy on the map that may make an Opportunity
Attack on the way: "Wolf and Worg may attack as you leave their reach". It asks the same rule the move
asks, on every stretch of the way, and says nothing after Disengage. It also names an enemy whose
Reaction is spent, because the player isn't shown that. The feet read in whole feet ("8 ft", before
"7.96").
