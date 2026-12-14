# A GM response reaches the player in beats

Design for [#956](https://github.com/pneuma-io/sylvia-gm/issues/956), in 0.4.2. Sections 1 to 4 are
for Daniel; sections 5 to 11 are for the reviewer.

## 1. In short

Today one player message can become minutes of work: time passes, a fight starts, initiative is
rolled, a companion and a monster take their turns. Sylvia shows every committed mechanic the
moment it commits (the map appears, hit points drop) but holds every word until the whole response
is finished and saved. In Daniel's try-out that was 3 min 20 s of moving numbers and no story.

After this change a response arrives as a series of **beats**. A beat is some of the GM's words
together with the game changes they explain. The GM narrates as it goes; Sylvia shows each beat as
soon as it is ready, and never shows a game change before the words that explain it.

"We go to Thornwall", from the opening of The Rift Awakening, would play like this:

| On screen | What Sylvia is doing |
| --- | --- |
| *"The GM is thinking…"* under your message | the GM reads the Plan and decides what happens on the road |
| **Beat 1.** "You take the north road out of the village. An hour on, where it dips toward the ford, the reeds shiver and two goblins step out, blades drawn." | the GM wrote those words beside its first calls (time passes, the encounter starts, initiative) |
| then the combat map appears, with the initiative order | those calls commit, right after the words |
| *"The GM is deciding what the goblins do…"* | the GM chooses the first goblin's action |
| **Beat 2.** "The nearer goblin rushes you, scimitar high." The attack card and your hit points follow. | words first, then that attack's result |
| **Beat 3.** "The blade bites your shoulder. It hops back, grinning." | the goblin ends its turn |
| **Beat 4.** Your companion's turn, the same way | |
| **The close.** "It's your turn. The second goblin is fumbling with a shortbow by the reeds." | the GM saves the response's lasting changes in the Campaign File, as now |

## 2. The rules

1. **Words first.** When the GM writes in-world words beside a tool call, those words are shown
   before the call runs.
2. **Then the mechanics those words introduce.** The results of the calls the GM made with those
   words (the map, a roll, hit points, a condition, an effect) appear right after the words.
3. **Anything not yet narrated waits for the next words.** A mechanic the GM made without words, an
   automatic engine step, and a companion's own decision are shown with the GM's next words.
4. **The close is as today.** The last words and the Campaign File disposition end the response.
   When the response ends, in any way, everything saved is shown.
5. **Shown means true.** A beat on screen is part of the story for good: a Stop, a failure, a Retry
   or a resume keeps it, and the GM carries on after it.

## 3. While nothing is ready

The live activity line under the player's message already says what kind of work is running. Its
labels become part of the game and stay honest: they say what kind of thing is happening, never
what happens.

| Work | Today | After |
| --- | --- | --- |
| a model request | Waiting for model | The GM is thinking… |
| a GM-controlled actor's decision | Waiting for model | The GM is deciding what the other side does… |
| a mechanic or automatic engine step | Waiting for tool | The GM is rolling and checking the rules… |
| a reference read (Plan, Character File) | Running a tool | The GM is checking their notes… |
| a companion's own decision | Waiting for model | Your companions are deciding… |

The line sits at the end of the story, after the last beat, so it reads as the GM pausing between
beats rather than a hang.

## 4. Decisions for Daniel

- **The map right after the lead-in words (rule 2), or with the next words?** I recommend right
  after: it is what you described ("explains… THEN the combat map changes"). The alternative holds
  every result until the GM's next words, which makes each actor's turn appear all at once.
- **Speech boxes in the middle of a response.** Words the GM writes beside a tool call are plain
  narration. An NPC who speaks mid-fight ("Surrender!") appears in quotes inside the narration; the
  speaker-labelled speech boxes and the out-of-character box stay for the close, where the Campaign
  File call carries them as today. Giving mid-response beats speech boxes would need a new
  narration tool and an extra model request per beat. I recommend plain narration for now.
- **What a dead response leaves behind** (section 6): the beats already shown count as established
  story, and the next response records their lasting changes. The alternative, saving the Campaign
  File after every beat, costs a model request per beat.

## 5. Holding the presentation, not the commit

Nothing about how mechanics commit changes. The engine, the saved state, the GM's context and
Retry read every committed result the moment it commits, exactly as now. Only what the player's
screen is shown of the **live** response is held.

The owner keeps one **presentation point** per live narration attempt: the canonical event
sequence and campaign revision the player has been shown. It starts at the attempt's start.

- `present_narration(campaign, attempt)` (new owner call) commits any buffered TALK as its segment,
  as `flush_narration` does, then moves the point to the latest committed event and revision, and
  appends the session's canonical references up to it (today these are appended only when the run
  ends, which is why the story column stayed empty for 3 min 20 s).
- **Story column:** shows the session's canonical references, so it shows exactly what has been
  presented. The end-of-run append adds only what is left.
- **Panels** (`campaign_panels`: map, hit points, conditions, inventory, cards): while a live
  attempt has a point behind the current revision, they are projected from the campaign as of the
  point. That state is rebuilt from the saved mutations' `before` values and the
  `participant_updated` consequences of the actions after it; nothing new is stored. Panel controls
  are already unavailable while the GM works.
- **Effects** key on revisions, so a beat's shots play when its point arrives, after its words.
- **The page** renders a beat's words, then applies its panel changes, as `renderPlayerProjection`
  already orders them.
- When the attempt ends (completed, stopped, failed, expired, interrupted) the point is dropped and
  everything saved is shown.

The agent drives the point with two events:

| Event (`ProviderEvent`) | Sent | Owner |
| --- | --- | --- |
| `Talk { text }` | the reply's in-world words, after the existing checks | buffers them (unchanged) |
| `Present` (new) | right after that `Talk`, before the reply's calls run (rule 1); again after the reply's tool batch, if the reply released words (rule 2) | `present_narration` |
| `Action` | each call, as now | commits it; it is not presented until the next `Present` |

A response's events, for the example in section 1:

```
Talk "You take the north road…"   Present     (beat 1 words on screen)
Action advance_time, start_encounter, roll_initiative   (committed, held)
Present                                        (map and initiative appear)
[GM decision request]   Talk "The nearer goblin rushes you…"   Present
Action attack                                   Present (card, hit points)
[model request]   Talk "The blade bites…"   Present   Action end_turn   Present
[isolated companion decision: Action, held]
[model request]   Talk "Mara steps in…"   Present (companion's result with the words) …
[close]   Campaign File   Talk (closing blocks)   complete_narration_attempt
```

Words are checked before they are released, as today: an empty reply, a repeated response, tool
syntax written as text and private planning are corrected and never shown. Prose with **no** call
in a round that requires one keeps today's handling (discarded, or held while a GM decision or the
player's declared action is open, and never shown). Only words that go with a call, or the close,
are released.

## 6. Failure, Stop, Retry and resume

Rule 5 replaces "held, not shown" as the thing that lets a response be revised: a released beat is
a committed TALK segment, so it is canonical from the moment it is shown.

| Case | What happens |
| --- | --- |
| Stop mid-response | Beats shown stay. The point is dropped, so held mechanics appear, with the usual notice ("Game changes were saved, but Sylvia couldn't finish the narration"). A redirected message continues the same turn after the shown beats. |
| Provider failure | The same, with the Retry card. |
| Retry | Continues the turn. The GM's context has the shown beats in order as its own words and the committed results after them as narration facts; its next words follow on and never repeat a beat. The narration-only Retry does the same from the saved result. |
| Resume after a restart or reconnect | Unchanged: a disconnected attempt keeps its point through its grace and replays what the page has not acknowledged; an expired one is interrupted as above. |
| Mechanics committed, words never arrived | Shown at the end of the attempt with the notice. Retry or the next response narrates them: they are in its narration facts, as committed-but-unnarrated results are today. |
| Words shown, then the call is refused | The words stay (rule 1 asks for the attempt, not its outcome). The GM's correction narrates the refusal in its next words. |
| The player leaves the interrupted turn behind | The beats stay in the story and count as established (section 7). |

## 7. Lasting truth: one disposition at the close

The Campaign File disposition stays once per response, at the close, and records the lasting truth
of the **whole** response, including the beats already shown. A disposition per beat would cost a
model request per beat (the Campaign File call must be alone in its batch).

If a response dies after a beat was shown and before its disposition, that beat is still saved, as
canonical story. Today Campaign State overrides older dialogue; the GM is now told that shown
narration **after** the latest Campaign File disposition is newer than Campaign State and is
established fact. Whichever response comes next (a Retry, a redirect, or the player's next message
after leaving the turn behind) is told, with the exact unsettled beats, that its disposition must
record their lasting changes too. So the story never says one thing while the GM acts on another:
State plus the unsettled shown beats is the truth until the next disposition folds them in.
Engine-owned facts (hit points, positions, combat, time the Ruleset tracks) are saved at commit
and need nothing new.

## 8. How the GM produces a beat

No new model request and no new tool. The GM already writes prose around its tool calls; today
Sylvia drops that prose (the in-turn assistant message keeps only the calls) and asks for the whole
response at the end. The beat comes from requests the turn already makes:

- **Lead-in:** the words the GM writes beside its first mechanics calls.
- **Each GM-controlled actor:** `SYLVIA_GM_DECISION_REQUEST` already asks per scope, and
  `SYLVIA_GM_EXACT_NARRATION_FACTS` already continues the GM with the committed results. They now
  ask the GM to narrate what has happened since its last words beside its next call, and to close
  the actor's turn with words beside the end-turn call.
- **The close:** the Campaign File disposition, as now. Its response blocks are the part not shown
  yet.

The in-turn exchange keeps the released words in the assistant message beside its calls, since
they are now part of the story.

## 9. Changed GM texts and prompt caching

`gm_system_contract_version` goes from 97 to 98 (with #952's change).

| Text | Change |
| --- | --- |
| `gm_system_prompt`, TOOLS AND TURN END | "Sylvia releases the response only after the disposition… prose without a call is held as an unsettled draft" becomes: narrate as you go; words beside a call are shown before it runs, so describe the attempt, never the outcome of a call you have not made; narrate results in your next words; the disposition records lasting truth for the whole response, including what was shown, and carries the closing words; shown narration after the latest disposition is newer than Campaign State. |
| `response_format_contract` | "Submit the complete response in the final Campaign File call" becomes the part of the response not shown yet; words beside other calls are plain narration. |
| `gm_decision_suffix` | "call it before narrating the handoff" becomes: narrate since your last words beside your next call; close the actor's turn with words beside the end-turn call. |
| `narration_facts_provisional` | "an unsettled draft… revise or discard it" becomes: your words beside a call were shown; continue after them, never repeat them. |
| `campaign_file_disposition_prefix` | adds: record the lasting truth of the whole response, including parts already shown. |
| `narration_texts.json` `ruleset_decision_active`, `player_intent_pending` | unchanged ("held and has not been shown" stays true for prose without a call). |
| new control, sent only when it applies | the unsettled shown beats a response must also record (section 7). |

Caching: the system contract changes once (one cache miss per campaign on its first request after
the update, as for any contract version). Within a turn the requests stay append-only; the only
difference is that an assistant message carries its words beside its calls, which is the same
bytes the next request appends. Across turns, history keeps the turn's words in order where they
were said, so a finished turn's history is the same bytes the in-turn exchange already sent. The
context ledger's append-only rule (architecture contract §13.1.1) holds.

## 10. Every connection, No Ruleset campaigns, read aloud

- **Connections:** beats are cut at complete model replies, which every route already delivers one
  at a time: the Anthropic, Responses and Gemini transports, local models, Claude Code (one native
  reply per step of Sylvia's loop) and the ChatGPT sign-in (the Codex turn stops at the first
  Sylvia tool call). A connection that cannot stream still delivers its beats in order.
- **No Ruleset campaigns** have no engine mechanics. Their response is usually one beat, the close.
  Words the GM writes beside a reference read are released before it, as in any campaign.
- **Read aloud:** 0.4.2 has no spoken narration. Beats are TALK segments in sequence order, so a
  reader added later speaks them in that order, one after another.
- **Harness, not gates:** no new limit, cap, timeout or wait. The precedent is the leading
  harnesses (Claude Code, Codex, OpenCode, Cline), which show the model's words between its tool
  calls as they arrive. Nothing is tuned to one model or one graphics card.

## 11. Contracts, measurement, and what this does not do

**Contracts.** Architecture §8.3 and the TALK line in the capture list (line 426), and the product
contract's TALK line (near line 934), change from "TALK streams provisionally… canonical only on
completion" to: a response is delivered as beats; each released beat is a completed TALK segment,
canonical when shown; the player's projection of a live response stops at its presentation point.
The interruption notice (product contract, "Player messages and reply presentation") gains "the story so far is kept".

**Where the 3 min 20 s went.** Measured on a live run of the same scene with Full Audit on:
requests, tokens in and out, and time per step. Findings and any plain waste fixed go in the
implementation PR.

**Not in this change:**
- word-by-word streaming inside a beat (each beat appears whole when its reply completes; the
  checks above run on whole replies);
- speech boxes in mid-response beats (section 4);
- a Campaign File disposition per beat (section 7);
- any change to how mechanics commit, to saved campaigns, or to the isolated companion's context.

**PRs, in order:** this note; #952 and #948; the owner's presentation point and session references
(sylvia-app, sylvia-store reads); the agent's beats and texts (sylvia-agent); the page's activity
labels; then the SRD Lite 0.3.33 bump with the one re-seed and re-record for all of them.
