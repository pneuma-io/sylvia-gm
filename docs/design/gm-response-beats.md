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
| **Beat 1.** "You take the north road out of the village. An hour on, where it dips toward the ford, the reeds shiver and two goblins step out, blades drawn." Then the combat map appears, with the initiative order. | the GM wrote those words with its first calls (time passes, the encounter starts, initiative); the calls committed, so the words and then their results are shown |
| *"Goblin's turn…"* | the GM chooses the first goblin's action |
| **Beat 2.** "The nearer goblin rushes you, scimitar high." Then the attack card and your hit points. | the attack committed; its words, then its result |
| **Beat 3.** "The blade bites your shoulder. It hops back, grinning." | the goblin ends its turn |
| *"Oren's turn…"*, then **Beat 4**, your companion's turn, the same way | |
| **The close.** "It's your turn. The second goblin is fumbling with a shortbow by the reeds." | the GM saves the response's lasting changes in the Campaign File, as now |

## 2. The rules

When the loader declares the application narrator, `call_mechanic` can carry a single
`narrate` string outside `arguments`. This is an explicit narration block for a provider that
stops at one call. The same block and visibility checks run before the action, and the same
batch release rule applies. The ledger keeps the original call with its words. The Ruleset
receives only `arguments`. Use the separate narrator for speech and multi-block beats.

1. **Words with what they describe.** When the GM sends in-world words in a `narrate` call with
   tool calls, Sylvia runs the calls first (the engine takes milliseconds). If they were carried
   out, the words are shown, then the results of those calls (the map, a roll, hit points, a
   condition, an effect). If any call was refused, the words are not shown: the GM corrects
   itself and writes new ones.
2. **What is carried out is shown, words or not.** A mechanic the GM made without words, an
   automatic engine step and an actor's own decision are shown as soon as they are carried out:
   the result cards say what happened. A batch with a refused call shows what it committed,
   without its words. Lead-in words written with a fight's start come first and the map follows
   them; a fight started without words shows its map with that first result instead of waiting
   for the close (#952).
3. **Words beside a call are the GM's own notes (#1029).** Text the GM writes beside its calls
   outside `narrate` is never shown: in a live fight a model wrote "Miss, pending action open.
   Complete it." beside completing a missed attack, and it stayed in the story as narration.
   Which words reach the story is decided by the reply's structure, never by reading the words:
   a `narrate` call's blocks, its single narration form on `call_mechanic`, the Campaign File's
   response blocks at the close, and a reply with
   no calls. Sylvia keeps the notes in its copy of the reply, and the next continuation tells the
   GM they were not shown and that words to show go in `narrate`. This is how leading harnesses
   keep a model's commentary beside its tool calls apart from what the user is shown: OpenAI's
   Harmony format puts tool calls and their preambles on a `commentary` channel and only `final`
   is "intended to be shown to the end-user"; Claude Code's brief mode shows its replies through a
   `SendUserMessage` tool rather than the text beside its calls; and an output tool (Pydantic AI's
   default) makes the answer a call, not free text. Sylvia does not try to detect planning in
   words.
4. **The close is as today.** The last words and the Campaign File disposition end the response.
   When the response ends, in any way, everything saved is shown.
5. **Shown means true.** A beat on screen is part of the story for good: a Stop, a failure, a Retry
   or a resume keeps it, and the GM carries on after it.

**A GM that never writes words beside its calls** (some connections and many small local models
do this) gives a response like this: *thinking…*; then the map and initiative as the fight starts;
then each goblin's move and attack card and hit points as they are carried out; the close brings
the words. Less to read than a narrating GM, but nothing sits unexplained for minutes, and nothing
is shown out of order.

## 3. While nothing is ready

The live activity line under the player's message already says what kind of work is running. Its
labels become part of the game and stay honest: they say whose turn it is or what kind of thing is
happening, never what happens.

| Work | Today | After |
| --- | --- | --- |
| a model request | Waiting for model | The GM is thinking… |
| a GM-controlled actor's or companion's turn | Waiting for model | *Name*'s turn… (for example "Dark Rift Wolf's turn…", "Oren's turn…") |
| the same, when the player can't see that actor | Waiting for model | The GM is deciding what happens next… |
| a mechanic or automatic engine step | Waiting for tool | The GM is rolling and checking the rules… |
| a reference read (Plan, Character File) | Running a tool | The GM is checking their notes… |
| the closing round, once the GM's decisions are done and control is back with the player | Waiting for model | The GM is writing the scene and saving the Campaign File… |

The name comes from the game state the player has been shown (section 5), so it can't announce a
fight before the fight is shown: until the map is shown, the line says "The GM is deciding
what happens next…". The line sits at the end of the story, after the last beat, so it reads as the
GM pausing between beats rather than a hang.

## 4. Decided

- **The map appears right after the lead-in words.** Decided (it is what Daniel asked for). A
  response with no lead-in words shows the map with its first beat, a result, instead of holding
  the whole fight for the close (#952).
- **One Campaign File save at the close**, and beats shown before it count as established story
  that the next response records (section 7). Decided by the coordinator.
- **Speech boxes appear live, with the beat that says them.** Daniel asked for it. Words the GM
  writes beside a tool call stay plain narration (until #1029: they are never shown, rule 3); a
  beat with speech uses a narration tool whose blocks are shown under rule 1. That is the next pull request, after this one; until it lands, an
  NPC who speaks mid-fight appears in quotes inside the narration, and the speech boxes come with
  the close as today.

## 5. Holding the presentation, not the commit

Nothing about how mechanics commit changes. The engine, the saved state, the GM's context and
Retry read every committed result the moment it commits, exactly as now. Only what the player's
screen is shown of the **live** response is held.

The owner keeps one **presentation point** per live narration attempt: the canonical event
sequence and campaign revision the player has been shown. A GM response run sets it with its
first `Present`, where the campaign is when the turn begins; that first call presents nothing.
Moving it always moves it to "now", so at that moment the current campaign *is* the presented one.
An attempt that is never presented has no point and is shown as it is played, as before: a
narration-only Retry (which can call no tool, D44) and the Builder. So the 0.4.1 comparison
recordings of those paths are unchanged.

- `present_narration(campaign, attempt, session)` (new owner call) commits any buffered TALK as its
  segment, as `flush_narration` does, appends the session's canonical references to what it
  presents, then moves the point to the latest committed event and revision and captures the panel
  projection (below). The references come first, so a read between the two steps sees the story
  ahead of the panels, never the panels moved with the story not yet given what they show: no fight
  map before its narration (#1010), and no map gone before the card that ends the fight (#1013).
  (Before beats these were appended only when the run ended, which is why the story column stayed
  empty for 3 min 20 s.)
- **Story column:** shows the session's canonical references, so it shows exactly what has been
  presented. The end-of-run append adds only what is left. `player_projection` and
  `player_projection_page` leave out the live attempt's events after the point.
- **Panels** (`campaign_panels`: map, hit points, conditions, inventory, cards): **captured, not
  rebuilt.** When the point moves, the owner computes the panel projection once, as a normal
  `campaign_panels` read with `after_revision` at the attempt's start revision, and keeps it with
  the attempt. While the attempt is live and the campaign is past the point, every
  `campaign_panels` read is answered from that capture. Capture is exact by construction (it is
  the real projection at that revision), where rebuilding earlier state backwards from mutations'
  `before` values could show wrong hit points through one missed case. No panel can be first asked
  for mid-response in a way the capture can't answer: the capture holds every surface, panel
  controls are already unavailable while the GM works, and detached panel windows read the main
  window's projection.
- **Effects:** the capture lists the attempt's actions up to the point, and the page plays a shot
  only for a record newer than its own effect revision (`preparePendingEffects`, released from
  `startPendingEffects` in `panel-host.js`). So in 0.4.2 a beat's existing shot effects play when
  its point arrives, after its words. Shots from before the response are not replayed.
- **The page** renders a beat's words, then applies its panel changes, as `renderPlayerProjection`
  already orders them.
- **The page looks again only when something changed.** The owner keeps a change counter per open
  campaign, bumped in the write path and by every change to what the page shows without a sequence
  (activity, a pending choice, provisional items, the Retry offer, the presentation point). The
  page's 500 ms cycle reads the counter with the activity line and does its full reads only when it
  moved, so a turn with N visible changes costs about N full reads (#968's timing). Each full read
  still returns the whole projection and the page replaces it, so everything computed from current
  state (card controls, current speakers, a result's call, the unsequenced items) stays right. That
  is the pull request after this one.
- **Anywhere the player looks** mid-response (scrolling back, switching or detaching panels,
  opening the map in its own window) reads these same owner calls, so nothing ahead of the point
  shows anywhere.
- When the attempt ends (completed, stopped, failed, expired, interrupted) the point and its
  capture are dropped and everything saved is shown.

The agent drives the point with one new event:

| Event (`ProviderEvent`) | Sent | Owner |
| --- | --- | --- |
| `Talk { text }` | the reply's in-world words, after the existing checks | buffers them (unchanged) |
| `Action` | each call, as now | commits it, held behind the point |
| `Present` (new) | after the reply's tool batch, when every call was carried out and something was committed, after its words if it had any (rule 1); and after a required transition, an actor's decision or a refused batch that committed something (rule 2) | `present_narration` |

`Action` calls `flush_narration` before it runs today, which would commit the words as a segment
before the calls. For a reply with words, the agent sends `Talk` after the batch instead, so the
canonical order is the true one: calls, then words, then `Present`. Within one presented step,
`present_narration` appends the session's reference to the words before the references to that
step's result cards, so the story reads words, then cards, then the panels change. A line the
Ruleset chose follows its own card (section 13). The canonical
sequence is not reordered; only the story's references for one step are.

A response's events, for the example in section 1:

```
[model request]   Action advance_time, start_encounter, roll_initiative   Talk "You take the north road…"   Present
[decision request]   Action attack   Talk "The nearer goblin rushes you…"   Present
[model request]   Action end_turn   Talk "The blade bites…"   Present
[isolated companion decision]   Action   Present
[model request] …
[close]   Campaign File   Talk (closing blocks)   complete_narration_attempt
```

Words are checked before they are released, as today: an empty reply, a repeated response, tool
syntax written as text and private planning are corrected and never shown. Prose with **no** call
in a round that requires one keeps today's handling (discarded, or held while a GM decision or the
player's declared action is open, and never shown). A reply with no call while the response still
owes its Campaign File disposition is held for the close, as today: the disposition can revise or
replace it (`revised_narration`; words beside the call are the GM's notes, never the response,
#1029), and its speakers are projected and checked there.

The agent sees what was committed after each batch, each automatic transition and each isolated
decision, from the snapshot it already reads: the latest canonical sequence against the presented
one.

## 6. Failure, Stop, Retry and resume

Rule 5 replaces "held, not shown" as the thing that lets a response be revised: a released beat is
a committed TALK segment, so it is canonical from the moment it is shown.

| Case | What happens |
| --- | --- |
| A reply's batch has a refused call | Its words are not released; they stay a draft in the exchange, as today, and the correction asks for new ones. Calls in the batch that committed before the refusal are shown without them (rule 2). |
| Stop mid-response | Beats shown stay. The point is dropped, so held mechanics appear, with the usual notice ("Game changes were saved, but Sylvia couldn't finish the narration"). A redirected message continues the same turn after the shown beats. |
| Provider failure | The same, with the Retry card. |
| Retry | Continues the turn. The GM's context has the shown beats in order as its own words and the committed results after them as narration facts; its next words follow on and never repeat a beat. The narration-only Retry does the same from the saved result. |
| Resume after a restart or reconnect | Unchanged: a disconnected attempt keeps its point through its grace and replays what the page has not acknowledged; an expired one is interrupted as above. |
| Mechanics committed, words never arrived | Shown at the end of the attempt with the notice. Retry or the next response narrates them: they are in its narration facts, as committed-but-unnarrated results are today. |
| The player leaves the interrupted turn behind | The beats stay in the story and count as established (section 7). |

## 7. Lasting truth: one disposition at the close

The Campaign File disposition stays once per response, at the close, and records the lasting truth
of the **whole** response, including the beats already shown. A disposition per beat would cost a
model request per beat (the Campaign File call must be alone in its batch).

If a response dies after a beat was shown and before its disposition, that beat is still saved, as
canonical story. Today Campaign State overrides older dialogue; the GM is now told that shown
narration **after** the latest Campaign File disposition is newer than Campaign State and is
established fact. Whichever response comes next is told, with the exact unsettled beats, that its
disposition must record their lasting changes too. So the story never says one thing while the GM
acts on another: State plus the unsettled shown beats is the truth until the next disposition folds
them in. Engine-owned facts (hit points, positions, combat, time the Ruleset tracks) are saved at
commit and need nothing new.

A beat counts as recorded once a later response's Campaign File disposition succeeds (updated or
unchanged, read from that response's saved tool results); a response that merely completes does
not record it (a Retry that only narrates has no disposition). The words are read from the whole
session: a Retry's own history ends at its basis, so the Retry is given the whole session for this
read, and a Retry (which shows no beats itself) is still told the unsettled words.

Tests, by name, each through the public session path (SRD Lite scenarios in
`crates/sylvia-owner/tests/srd_lite_scenarios.rs`, through the production session loop with a
scripted model; each checks the next request carries the beat and the control, and that the turn
after the disposition still has the beat in the story but no control):
- `unsettled_beats_are_recorded_by_retry` (the model service fails after the beat; the player
  Retries)
- `unsettled_beats_are_recorded_by_a_redirect_after_stop` (the player leaves the failed turn with
  "Discard and send": their message redirects it, keeping what it saved)
- `unsettled_beats_are_recorded_by_the_next_message_after_leaving_the_turn` (Stop Session, Resume,
  then the next message)
- `next_message_contradicting_an_unsettled_beat_keeps_the_beat_and_resolves_from_it` (the beat
  said "you are on the road"; the player writes "I stay in the village": the GM is given both,
  with the road as established fact to resolve the message from, and the road stays in the story.
  What a real model then writes is checked in the live run, not by a scripted reply)

### The closing scene first

Once the GM's decisions are done and the engine has handed the decision back to the player (in a
fight, when the player's turn comes round), the GM shows its closing
scene first, in a `narrate` call on its own: it is shown at once, as any beat is, and the player
reads it while the GM writes the Campaign File. The disposition that follows records the lasting
truth of the whole response, this scene included, with no words of its own: it is offered without
`revised_player_facing_response`, and one that supplies it anyway is refused
(`campaign_file_scene_already_shown`) with nothing changed. Three rules hold:

- The turn ends only when the disposition settles, so a refused disposition is corrected before
  any message the player queued meanwhile runs.
- The disposition can't revise the scene the player has read. When the Ruleset refuses a change
  that scene tells, it can add to it: the update is offered `revised_player_facing_response` again,
  for a short passage that continues the scene and says in the story that the change didn't happen.
  The passage is shown after the scene once the disposition settles. With it the file may be
  declared unchanged; without it, that is refused, and the answer names both ways out. A passage the
  GM shows with `narrate` after the refusal counts too. Any other refusal is corrected as before.
- Stop during the disposition leaves the scene in the story; it is an unsettled beat, and the next
  response's disposition records it as above.

A call carried out after the scene, or beside its words, makes the words an ordinary beat again,
and the response closes as before. Tests: `the_closing_scene_is_shown_before_its_disposition`,
`a_disposition_cannot_replace_the_shown_closing_scene`,
`a_stop_during_the_disposition_leaves_the_closing_scene`,
`a_passage_after_the_shown_scene_says_a_refused_change_did_not_happen`,
`a_passage_shown_at_once_after_the_refusal_is_not_asked_for_again` and
`a_retry_after_the_refusal_still_adds_the_passage_to_the_shown_scene` in the same scenarios, and
`crates/sylvia-agent/tests/story_first.rs` and `campaign_file_refusals.rs`.

## 8. How the GM produces a beat

No new model request and no new tool. The GM already writes prose around its tool calls; today
Sylvia drops that prose (the in-turn assistant message keeps only the calls) and asks for the whole
response at the end. The beat comes from requests the turn already makes:

- **Lead-in:** the words the GM writes with its first mechanics calls.
- **Each GM-controlled actor:** `SYLVIA_GM_DECISION_REQUEST` already asks per scope, and
  `SYLVIA_GM_EXACT_NARRATION_FACTS` already continues the GM with the committed results. They now
  ask the GM to narrate what has happened since its last words with its next call, and to close
  the actor's turn with words alongside the end-turn call.
- **In a fight, when it is true (#1011):** live, models made a fight's calls with no words beside
  them and kept the narration for the close, so the player saw minutes of result cards before
  any words. The continuation record now adds a line, only in a fight and only when `narrate` is
  offered, when the player's last presentation showed results with no words since the GM's last
  words: describe what happened in a narrate call beside the next calls. A second line, when a
  GM-controlled actor acts, asks for its action in a narrate call beside its calls. Words shown
  in `narrate` clear the first; words beside the calls are never shown (#1029), so they don't. A
  refused batch that commits nothing shows nothing and changes neither, and nor does a required
  engine transition (a turn's start), which is the engine's bookkeeping after the GM's call. Nothing is refused: it is information at the point
  of decision.
- **The close:** the Campaign File disposition, as now. Its response blocks are the part not shown
  yet.

Sylvia's copy of each reply keeps the model's own words beside its calls, though they are never
shown (#1029), so the GM always sees what it wrote. That copy is also what lets a kept Claude Code
process continue (`continuation` compares it with what the process said; 0.4.1's copy dropped
words beside mechanics, which forced a fresh process at every narrated beat). Words beside a
refused call are never shown to the player, nor are words beside calls that were carried out, and
the correction or the next continuation record says so in plain words, so the GM doesn't build on
text the player hasn't read. Every transport carries text beside calls in a past
assistant message; a request-shape test per transport checks it.

## 9. Changed GM texts and prompt caching

`gm_system_contract_version` goes from 97 to 98 (with #952's change), then to 99 (#1029: words
beside calls are never shown, so a campaign saved under 98's texts is told the contract changed).

| Text | Change |
| --- | --- |
| `gm_system_prompt`, TOOLS AND TURN END | "Sylvia releases the response only after the disposition… prose without a call is held as an unsettled draft" becomes: narrate as you go; words written with calls are shown once those calls are carried out, so describe the attempt, never the outcome of a roll you have not seen; narrate results in your next words; the disposition records lasting truth for the whole response, including what was shown, and carries the closing words; shown narration after the latest disposition is newer than Campaign State. |
| `response_format_contract` | "Submit the complete response in the final Campaign File call" becomes the part of the response not shown yet; words written with other calls are plain narration. |
| `gm_decision_suffix` | "call it before narrating the handoff" becomes: narrate since your last words with your next call; close the actor's turn with words alongside the end-turn call. |
| `narration_facts_provisional` | "an unsettled draft… revise or discard it" becomes: your words with those calls were shown; continue after them, never repeat them. |
| `campaign_file_disposition_prefix` | adds: record the lasting truth of the whole response, including parts already shown. |
| `narration_texts.json` `ruleset_decision_active`, `player_intent_pending` | unchanged ("held and has not been shown" stays true for prose without a call). |
| new control, sent only when it applies | the unsettled shown beats a response must also record (section 7). |
| new `narration_facts_unworded`, `narration_facts_gm_actor`, sent only when they apply | in a fight: results shown with no words since the GM's last words; a GM-controlled actor acting (#1011, section 8). The contract version is unchanged. |
| #1029, contract 99: `gm_system_prompt`, `response_format_contract`, `narration_facts_provisional`, `refused_batch_words`, `narrate`'s description | `narrate` carries the words between calls; text beside a call outside `narrate` is never shown and stays the GM's own note; the continuation record after such a batch says it was not shown and that words to show go in `narrate` or the final response; a refused batch's words to show go in a `narrate` call beside the corrected calls. |

Caching: the system contract changes once (one cache miss per campaign on its first request after
the update, as for any contract version). Within a turn the requests stay append-only; the only
difference is that an assistant message carries its words beside its calls, which is the same
bytes the next request appends. Across turns, history keeps the turn's words in order where
they were said, so a finished turn's history is the same bytes the in-turn exchange already sent.
The context ledger's append-only rule (architecture contract §13.1.1) holds.

## 10. Every connection, No Ruleset campaigns, read aloud

- **Connections:** beats are cut at complete model replies, which every route already delivers one
  at a time: the Anthropic, Responses and Gemini transports, local models, Claude Code (one native
  reply per step of Sylvia's loop) and the ChatGPT sign-in (the Codex turn stops at the first
  Sylvia tool call). A connection that cannot stream still delivers its beats in order. A model
  that writes no words with its calls still has each result shown as it is carried out (rule 2). The live check reports
  which connections wrote words with their calls and which didn't.
- **No Ruleset campaigns** have no engine mechanics, so their response is one beat: the close.
  Words the GM writes beside a reference read are its own notes (rule 3); the response comes at
  the close, because the No Ruleset check (`ruleless_play.rs`) reviews the complete response for
  game language before anything is shown, and may ask the GM to rewrite it.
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
The interruption notice (product contract, "Player messages and reply presentation") gains "the
story so far is kept".

**Where the 3 min 20 s went.** Measured on a live run of the same scene with Full Audit on:
requests, tokens in and out, and time per step. Findings and any plain waste fixed go in the
implementation PR.

**Not in this change:**
- word-by-word streaming inside a beat (each beat appears whole when its reply's calls have run; the
  checks above run on whole replies);
- speech boxes in mid-response beats (added by the next pull request: section 12);
- a Campaign File disposition per beat (section 7);
- any change to how mechanics commit, to saved campaigns, or to the isolated companion's context.

**PRs, in order:** this note; #952 and #948; the owner's presentation point, capture and session
references (sylvia-app, sylvia-store reads); the agent's beats, turn boundaries and texts
(sylvia-agent); the page's activity line; then the SRD Lite 0.3.33 bump with the one re-seed and
re-record for all of them.

## 12. Speech in beats

Speech boxes appear live, with the beat that says them, not only at the close.

**How a beat carries speech.** Words written beside calls are never shown (rule 3, #1029): free
text has no reliable speaker, and no reliable sign that it is narration at all. A beat that has speech uses one narrative-state call, `narrate`, whose only
argument is `blocks`, the same block shape as the close's `revised_player_facing_response`
(`narration`, `npc_utterance` with `speaker_id`, `speaker_name` and `spoken_words`, `ooc`). It sits
in the same reply as the calls it describes and is shown under rule 1: when every call in the reply
is carried out, its blocks are shown, then the calls' results; if any call is refused, nothing is
shown and the GM writes again. A `narrate` call alone in a reply (talk with no mechanics) is shown
at once. It records nothing; the close still records the lasting truth of the whole response.

**A refused `narrate` beside calls that were carried out.** The calls stand: a bad speaker never
undoes or holds back a committed roll. Their result cards are shown, the `narrate` words are not,
and the refusal says so; the GM sends the words again in a `narrate` call on its own, which is
shown at once.

**Where it is offered.** In every DM request of a Ruleset campaign that offers the Campaign File
update, on every route, from the first request, and in every round: GM decision rounds keep it
while they withhold the Campaign File update. It is a narrative-state tool, so a loader route
declares it in full and never reaches it through `call_mechanic`. A No Ruleset campaign doesn't
offer it (section 10). A Retry shows its response once, so a `narrate` there is not shown on its
own and its result tells the GM to put the words in the final response.

**One form per beat.** If a reply has both words beside its calls and a `narrate` call, the blocks
are the beat and the words are not shown; the call's result says so. Two `narrate` calls in one
reply are shown in call order. The close's blocks stay "the part of the response not yet shown".

**Speakers.** Checked at the call, as the close's are, except that nothing is recorded: a
`speaker_id` is a Campaign Entity or visible participant the campaign knows at that moment, and a
named NPC the Campaign File has not recorded yet speaks as `anonymous` with `speaker_name`. A box
keeps the label it was shown with; labels follow current visibility as they do for every saved line.

**Picture slot.** Each speech box starts with an empty `span.speaker-portrait`, with
`data-speaker-name` (the label the box shows), `data-speaker-id` while the box shows a known
speaker's name, and `aria-hidden="true"`. A box labelled "Unknown speaker" carries no identity, so a
hidden speaker's identity never reaches the page. Nothing about portraits goes to the model.

**What the GM is told.** The `narrate` description and one sentence of `response_format_contract`:
speech in a beat goes in a `narrate` call beside the calls it describes, as the same blocks.

Tests: `sylvia-owner` `srd_lite_scenarios` (`speech_in_a_beat_is_shown_with_its_call`,
`a_refused_batch_shows_none_of_its_speech`, `a_refused_speaker_holds_back_only_the_words`);
`sylvia-domain` `saved_lines_take_current_labels_and_keep_only_shown_identities`; `sylvia-app`
`speaker_labels`; `tests/frontend_python_hosted.test.cjs` (the portrait slot).

## 13. Lines the Ruleset chose

A Ruleset can write a line for the player itself, so a call's words can match its outcome without
another model request: the GM gives a line for each outcome (a hit, a miss) and the Ruleset shows
the one that happened. The engine's `narrate` effect already writes narrative directives into a
call's result; a directive of style `player_facing` is such a line (`beats::PLAYER_FACING_STYLE`).

**Shown after the call's card.** In a response shown in beats, the text of a carried-out call's
`player_facing` directives is shown as words of its own, right after that call's result card. The
line tells how a roll turned out, so the player sees the roll first. One reply with two attacks
reads: the GM's lead-in, the first card, its line, the second card, its line. Several lines of one
call read as one passage. The Ruleset chose the line from what was carried out, so it is shown even
when other words of the same reply were refused or held back (rule 1 holds back the GM's words,
which were written before the outcome was known), and when the reply has no words at all.

The agent gives the lines to `Present`, each with its call's action, and
`authority::narration_attempts::present` saves each as a TALK segment and places its reference
after the last event of its action. The canonical sequence is not reordered.

**What the GM is told.** The call's result lists the lines in `shown_to_player`, with an
instruction to continue after them rather than repeat them; they are taken out of its
`narrative_directives`. Directives of any other style stay guidance for the GM in that list, as
before: SRD Lite's fight start writes one (style `system`), which is never shown.

**Where it applies.** Only a response shown in beats (the DM run). A Retry or the Builder shows its
response once, so the directive stays in the result the GM reads, as any directive does. A Ruleset
that writes no `player_facing` directive changes nothing.

Tests: `sylvia-owner` `srd_lite_scenarios` (`a_line_the_ruleset_chose_is_shown_with_its_result`,
`a_line_the_ruleset_chose_is_shown_beside_refused_words`,
`a_monsters_hit_is_told_after_its_card` and its miss, kill and turn-end cases,
`a_ruleset_without_lines_for_the_player_shows_as_before`), on a copy of SRD Lite whose
`prepare_srd_creature` writes a line for the player and one for the GM, and on SRD Lite as it ships.
