# A spell known from two sources is cast with the better one

- Part: Playing
- Why: a character who knew a spell twice, from Magic Initiate and a class for instance, could never cast it from a
  panel. The refusal was "Select one saved spellcasting grant for this spell; multiple sources require spell_grant."
- Test: `srd_lite_scenarios` `a_spell_known_from_two_sources_is_cast_with_the_better_one`

Of the sources that can cast the spell with the slot, cantrip or free use chosen, SRD Lite uses the one with the
highest ability score. The Game Master can still name another with `spell_grant`.
