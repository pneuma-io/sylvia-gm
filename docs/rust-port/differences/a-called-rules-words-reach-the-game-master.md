# What a called rule tells the Game Master reaches them

- Part: Rulesets, packages and other content
- Why: a rule that calls another took the called rule's results and dropped its words, so anything the inner
  rule said to the Game Master, or for the player, was lost.
- Test: `what_a_called_tool_narrates_reaches_its_caller` in `crates/sylvia-engine/tests/called_tool_narration.rs`.

A rule's `narrate` lines now belong to the action, whichever of its rules says them. They arrive once, in the
order they are said: the calling rule's lines before the call, then the called rule's, then the rest. This holds
however the call hands its values back, and however deep the calls go.

The rules that come with Sylvia say nothing different: only three of SRD Lite's rules narrate, two of them are
called by other rules, and those calls pass them no line to say. A ruleset of your own whose called rules narrate
now has those lines heard.
