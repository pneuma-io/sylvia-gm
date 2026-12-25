# On an enemy's turn, the roll's card stands before the words that tell how it turned out

- Part: Playing
- Why: the story said whether an enemy's attack hit, and only then showed the card with the roll.
- Test: `srd_lite_scenarios` `a_monsters_hit_is_told_after_its_card`, with its miss, kill and
  turn-end cases, and `display_changes` `each_line_the_ruleset_wrote_follows_its_own_result`

The Game Master writes a line for a hit, a miss and a kill before the roll, and the Ruleset picks
the one that happened. Sylvia showed that line in front of the action's card. It now comes right
after it, for any Ruleset that writes such lines and for the line that tells how a turn ends. The
Game Master's lead-in still comes first. With two attacks in one reply, each line follows its own
card. The player's own attacks already read this way.

The Game Master is asked and told what it was before, with one change: when a later request reads an
earlier reply back to it, a blank line stands between the passages the player saw one after another.
They used to run together where a card stood between them.

Stories already saved keep their order.

The Story leaves out a Game Master reply that was saved a second time. It never leaves out one of
these lines, even when it repeats the words before it, and it ignores them when it looks for such a
copy: `frontend_saved_sessions.test.cjs`.
