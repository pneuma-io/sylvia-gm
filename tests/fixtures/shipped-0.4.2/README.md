# Shipped rules as of 0.4.2

A byte-for-byte copy of the rules Sylvia GM 0.4.2 shipped, in the repository's own layout:

- SRD Lite 0.3.41 and its SRD 5.2.1 reference (`rulesets/srd-lite`);
- the Rift Awakening Plan (`campaign-plans/rift-awakening/plan.json`), for a new campaign's starting state.

Riichi Mahjong 0.1.1 shipped unchanged from 0.4.1 and is in `tests/fixtures/shipped-0.4.1`.

**Who reads it.** The rules update scenarios in `crates/sylvia-owner/tests/srd_lite_scenarios.rs` that start a campaign on the rules 0.4.2 shipped and take the rules in this checkout: a saved 0.4.2 campaign must always be able to update.

**Never edit these files.** They are what players' campaigns hold. Git stores each file once, so an unchanged file adds nothing to the repository's size.
