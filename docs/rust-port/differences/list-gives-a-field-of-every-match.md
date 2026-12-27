# An expression may read a field of every matching record in a list

- Part: Rulesets, packages and other content
- Why: `lookup` gives the first match only, so a control or a condition couldn't offer everything of
  one kind that a character has in a list, such as the songs among what a sailor learned.
- Test: `sylvia-engine/tests/expression_eval_vectors.rs` (`a_record_is_looked_up_in_a_list`).

`lookup_all(list, key, value, field)` gives a list of `field` from each record whose `key` equals
`value`, in the list's order. A matching record without the field gives nothing. The list is empty when
nothing matches or the list is null. `lookup_all(` was an unknown function before, and the message
listing the functions now names it. The runtime definition an author's assistant reads now describes
`lookup` too, which it had left out.
