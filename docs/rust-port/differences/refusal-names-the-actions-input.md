# A refusal names an input the Game Master's tool has

- Part: Playing
- Why: a rule can call another, and the called rule's refusal named its own parameter. The Game Master had
  no such input to correct, so it tried something else or asked the player a question that made no sense.
- Test: `crates/sylvia-engine/tests/called_rule_refusals.rs`.

When a rule passes one of the action's inputs on unchanged and the called rule refuses it, the refusal now
names the action's input. Casting Polymorph without a new form says that `transformation_form` is missing,
where it said `form_id`. It holds through any number of rules in between, for every Ruleset. A value that a
rule worked out on the way still has the called rule's name.
