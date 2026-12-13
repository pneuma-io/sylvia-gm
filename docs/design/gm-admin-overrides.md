# GM admin overrides and turn reversal

Design for [#670](https://github.com/pneuma-io/sylvia-gm/issues/670), for 0.5. Daniel, 5 Dec 2026:
"yeah that admin thing sounds good too, 0.5".

Sections 1 and 2 are the product parts for Daniel. Sections 3 to 13 are for the reviewer.

## 1. In short

- **The GM can step outside the rules when asked.** When the player asks out of character
  ("OOC: give Ren 9999 HP", "OOC: undo that last turn, I misclicked"), or when the GM spots a
  mistake it or Sylvia made, the GM uses one new tool, `gm_admin_override`. It can set values the
  rules tools can't reach, or put the campaign back to how it was before recent turns.
- **It always says so.** Every override shows in the chat as its own "GM admin override" card,
  with what changed and the reason:

  > **GM admin override** · Player request
  > Ren Durp: HP 12 → 9999
  > Reason: the player asked for a cheat.

  The same label is kept in the saved history, the GM sees it in later turns, and it travels in
  campaign exports, so an odd number is never mistaken for normal play.
- **Sylvia still checks the value.** An override can't break a save. A value of the wrong type,
  a path that doesn't exist, or one the Ruleset's own state rules forbid is refused. Nothing
  changes, and the GM is told exactly why.
- **Reversing turns.** "Put it back to before the last 2 turns" restores everything the game
  tracks (HP, positions, inventory, combat, Campaign File notes) to how it was then. The chat
  keeps the reversed turns, greyed out under "Reversed by GM admin" with the reason, and their
  dice cards stay visible, marked reversed. Nothing is deleted.
- **Undo.** Every override card has an **Undo** button for the player, so a GM correction the
  player didn't want can be taken back.
- **Free to store.** Sylvia already saves the value before and after every change it makes,
  so a turn's save point costs nothing extra.

## 2. Decisions for Daniel

Each has my recommendation. Work that doesn't depend on the answer carries on meanwhile.

1. **Does the player confirm each override before it applies?** Recommended: no. Every override
   applies at once, and every override card has an Undo button, whether the player asked for it
   or the GM made a correction. This is #670's default, with Undo on both kinds so there is one
   rule. The alternative is that the GM's corrections wait on a Confirm button.
2. **Does a campaign get a "modified" marker?** Recommended: yes. Once a player-requested
   override has applied, the campaign shows a quiet "Modified" tag on Home and in its header.
   Corrections don't set it, and it stays after an Undo.
3. **How far back can turns be reversed?** Recommended: to any turn since the campaign began, or
   since its latest rules update or added adventure, whichever is later. Reversing past those
   would mean undoing a package change, which is a different job.
4. **Does reversing also take back the Campaign File notes written in those turns** (memories,
   the current scene, Plan Progress)? Recommended: yes, so the GM's notes agree with the
   restored game.
5. **Should the player get a "reverse to here" button on each turn, without asking the GM?**
   Recommended: not in 0.5. The player asks in OOC, the GM decides, and there is one path.
6. **Can an override change a character's Character File baseline** (level, class, ability
   scores in the file itself)? Recommended: not in 0.5. It can change the live values the GM
   sees (HP, conditions, inventory, ability scores in play) and Campaign State records. The
   Ruleset's own level-up and bookkeeping tools own the baseline.

## 3. The tool

One host tool for every campaign, with or without a Ruleset: `gm_admin_override`. It is always
on the GM's list, and the GM decides when a request warrants it. Sylvia doesn't judge whether a
reason is good enough. It records the reason and checks the value.

Its arguments are a serde type parsed where the call enters `sylvia-app`, never a JSON map read
by key:

```rust
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminOverride {
    pub reason_kind: ReasonKind,
    /// The reason in the GM's words, shown on the card: 1 to 500 characters.
    pub reason: String,
    pub change: AdminChange,
}

#[derive(Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum ReasonKind {
    /// The player asked, out of character: a cheat, a wish, a do-over.
    PlayerRequest,
    /// A mistake by the GM or Sylvia that the Ruleset's tools can't fix.
    Correction,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AdminChange {
    /// Replace one or more values together, checked as one change.
    Set { values: Vec<SetValue> },
    /// Restore the campaign to how it was before the last `turns` player turns.
    ReverseTurns { turns: u32 },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetValue {
    /// A path into the state view the GM is sent (section 4).
    pub path: Vec<PathStep>,
    pub value: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum PathStep {
    Key(String),
    Index(u32),
}
```

`Set` takes a list, so dependent values change together. For example, HP 9999 and maximum HP
9999 are checked as one state, not as an HP above its maximum followed by a fix.

The reply is typed too (`AdminOverrideReply`, serialised once at the boundary). It returns the
change in words, each value before and after, the new campaign revision and, for a reversal, the
reversed turns with the first words of each player message. A refusal goes back to the model as
a tool error with the exact path and reason, like every other refused tool. The harness doesn't
end the turn over it.

The Simplify lane (#916) is setting the shared pattern for typed tool arguments. If its pattern
lands on main before this tool's PR, the tool follows it. If it doesn't, the types above are
plain serde, and the Simplify lane will be told so it can fold them in.

## 4. What an override can reach, and how Sylvia checks it

### Paths

The GM names a value by the path it already sees in `SYLVIA_GM_FRESH_CAMPAIGN_STATE` and
`SYLVIA_GM_CAMPAIGN_STATE_UPDATE`, so there's nothing new to learn:

| Target | Path | Example |
| --- | --- | --- |
| A Ruleset-owned value | `campaign_state`, `ruleset_owned_values`, `<namespace>.<key>`, then any depth | `["campaign_state", "ruleset_owned_values", "sylvia.srd-lite.bg3.entities", "ren-durp", "hp"]` |
| A Campaign State record's fields (any campaign, and how No Ruleset campaigns hold their party and world) | `campaign_record`, `<record id>`, `attributes`, then any depth | `["campaign_record", "pc-ren", "attributes", "carrying"]` |

The Ruleset-owned values are the `campaign_state` table's rows (`namespace`, `state_key`). The
override writes them as an ordinary action, through the same path a mechanic's mutations take.
Records are written as continuity commands (section 9).

### Checks, in order

Sylvia refuses the whole change, and nothing is written, when any check fails:

1. **The path exists.** A Ruleset path must name a value that is already there: no new
   top-level keys and no typo'd fields. A record path must name an existing entity record; new
   fields inside its `attributes` are allowed, because attributes are free-form by design
   (`no-ruleset-campaigns.md` section 4).
2. **Engine-private state is out of reach.** A key the Ruleset declares with `visibility:
   engine` is refused, because the GM can't see it either.
3. **The type stays the same.** A whole number stays a whole number, a list stays a list, and
   so on. A value that is `null` now may become any type.
4. **The Ruleset's declared state schema passes.** When the key has a `state_schemas`
   declaration, the whole new value is checked against it with
   `plan_state_admission::validate_starting_declarations`. That's the check a rules update
   already runs on saved values, so a refused override reads like a refused rules update
   ("Saved field … must be at most 20").
5. **The campaign still reads back.** Inside the transaction, the campaign snapshot is read as
   it would be on reopen. A failure rolls back.

The issue's "9999 HP (or the maximum the state allows)" falls out of these checks. SRD Lite
declares no ceiling for `hp`, so 9999 applies, and a Ruleset that declares one gets its maximum
in the refusal message, so the GM can retry with it.

What the checks don't promise: a value that passes can still be one the engine later refuses in
play. For example, a list item that doesn't have the shape a mechanic expects. That refusal goes
back to the model like any engine refusal, and the GM can correct it or reverse the turn. Sylvia
validates what it can know for certain and doesn't guess at more.

### Out of reach, and where the GM is pointed instead

A path outside the two forms is refused, and the refusal names the tool that does make the
change, so the GM can still help the player:

| The GM aims at | The refusal says |
| --- | --- |
| A character's Character File (level, class, ability scores or features in the file itself; decision 6) | "A character's Character File changes only through the Ruleset's own tools: `<tools>`. Use one of them, then an override for any live value it leaves." `<tools>` lists the Ruleset's tools that write character data, read from its declarations when the refusal is built. For SRD Lite that is `level_up_srd_character` and `award_srd_advancement`, plus the Campaign File tool's `update_character` note where the Ruleset declares character bookkeeping. |
| The current scene, Plan Progress, reveals, memories or notes (`campaign_state` paths outside `ruleset_owned_values`) | "This is a Campaign File note, not a rules value: correct it with `update_campaign_file` (`update_scene`, `update_plan_progress`, `record_memory`, …)." Those notes aren't bound by rules, so the GM's ordinary tool already reaches them. |
| A Ruleset value in a No Ruleset campaign | "This campaign has no Ruleset values; use a `campaign_record` path." |
| Engine-private state | "This value belongs to the Ruleset's engine and isn't visible to the GM, so it can't be overridden." |

The player hears this from the GM in the GM's own words. Sylvia shows only the refused card
(section 5).

## 5. The card and where the label appears

### In play

A distinct card at the override's point in the chat. It is not a dice card or a narration box:
a muted amber edge, a small wrench mark and the label "GM admin override" in text, so it reads
without colour. It shows:

- the reason kind in words ("Player request" or "Correction") and the GM's reason;
- each change on its own line, in names, not ids: "Ren Durp: HP 12 → 9999". The words are made
  from the path and the before and after values, using the entity's or record's `name` when it
  has one, so the label can't say something the change didn't do;
- for a reversal: "Reversed 2 turns, back to before 'I open the chest…'";
- **Undo** (section 7), disabled while the GM is working;
- a refused override shows as a compact card, "GM admin override refused · nothing changed", with
  the refusal in words. The player then sees that the GM tried.

### Reversed turns

The turns stay where they were, greyed, under a strip "Reversed by GM admin · <reason>". Their
narration, speech and dice cards stay readable. Each result card in them gets a "Reversed" tag,
and its buttons are disabled.

### In saved history, the GM's context and exports

- **History:** the override is a committed action (or continuity batch) with its own before
  and after values, plus one labelled entry (section 10) in the GM session's history. Reopening
  shows the same cards.
- **The GM's context:** the GM's own tool call and its result are already part of the
  conversation Sylvia keeps for the GM (the context ledger), so later turns see the label and
  reason without anything extra. Section 8 has the details.
- **Exports:** the portable export (`.sylvia-gm-campaign`) already copies the campaign's
  actions, mutations, continuity records and session messages, so overrides, reversals and their
  labels survive export and import as they are. The import check (`archive_validation`) learns
  the new labelled entry, so it can tell a genuine one from a damaged one.
- **WebUI:** it renders the same page scripts, so the card, the reversed strip and Undo appear
  there too, including the phone layout (`webui-mobile.css`). Nothing is WebUI-only.

### Several players

Today a campaign has one player. The WebUI is that player's own Sylvia reached from another
device (`webui/mod.rs`: one owner, one campaign session), and multiplayer is post-Alpha
(product contract section 9). Several browsers can still be open on one campaign at once, for
example a phone and the desktop, or two people sharing one sign-in. For that case:

- **Who may ask:** anyone typing in the campaign. Every browser on it is the same player, and
  the GM decides as it would for one.
- **What the others see:** the same card at the same point in the chat, at the same time, from
  the same saved projection every browser reads. A reversal greys the same turns everywhere.
  A browser that was mid-way through composing a queue sees it marked stale (section 7).
- **Who may press Undo:** any of them, when the GM isn't working. A second press after the
  first is refused as already undone, through the same revision fence every action has.

When multiplayer arrives, it needs its own rule: who may ask for a change to another player's
character, and whose Undo counts. That belongs to the multiplayer design, not to this item.

## 6. Turn save points

**A save point is the campaign revision when a player turn began.** Nothing is copied.

Every change to game state already records its before and after value:

- Ruleset-owned values in `mutations` (`before_json`, `after_json`);
- characters' live data in `consequences` (`participant_updated` with `before` and `after`);
- Campaign State records in `campaign_continuity_records`, which are append-only with a
  `status` and an `admitted_revision`.

The value at any earlier revision is the current value with every later change undone, newest
first. Turns record their starting revision (`turns.created_revision`).

- **What is saved:** nothing new. The before values are already in the database.
- **How many are kept:** every turn back to the limit in decision 3. There is no count limit,
  so nothing is added to `docs/architecture/harness-limits.md`. Claude Code checkpoints every
  prompt and Cline every step, neither with a count limit.
- **Cost:** no extra storage. A reversal reads the changes since the save point and writes one
  restoring change. Its time grows with the number of changes, which is milliseconds even for a
  long fight.

A *player turn* here means one player message (or player control) and everything the GM did in
reply, up to the point where the player could act again. That's the same unit as Claude Code's
rewind. A fight with several combat rounds inside one player turn reverses as one turn.

## 7. Reversal and Undo

### Reversing turns

`ReverseTurns { turns: n }`, called during the turn in which the player asked:

1. **Find the save point:** the start revision of the player turn `n` turns before the current
   one. The current turn, which holds the player's request, is never reversed.
2. **Refuse plainly** if:
   - a rules update or an added adventure lies between the save point and now ("Turns before
     the rules update to SRD Lite 0.3.33 can't be reversed; the earliest is 4 turns back");
   - a campaign ending was chosen between the save point and now;
   - fewer than `n` turns exist;
   - a pending mechanics choice is waiting for the player.

   The full list is in the table below.
3. **Restore, in one transaction, as one action:**
   - every Ruleset-owned value changed since the save point gets its value at the save point,
     written as ordinary mutations whose before values are today's;
   - each character's live data is restored the same way;
   - for each Campaign State record changed since the save point, an entry is appended: its
     latest payload at the save point, or `retired` if it didn't exist then. History is
     appended, never rewritten.
4. **Record** the reversal's labelled entry with the reversed turns' identities and their message
   range, which is how the page knows what to grey out.

A reversal is itself a change with before values, so it can be undone or reversed like any
other.

### What a reversal does with each thing a turn writes

Every kind of thing a player turn can write has one of three outcomes:

- **Restored:** put back to its value at the save point.
- **Kept, marked:** stays in the record, shown as reversed, never acted on again.
- **Refused:** the reversal won't cross it, and says why in plain words.

The last column is the session or test that proves the row. Each restoring row has its own.

| What a turn writes | Where it is saved | Reversal | Proved by |
| --- | --- | --- | --- |
| Ruleset-owned values: HP, conditions, resources, inventory in play, creatures | `campaign_state`, before values in `mutations` | Restored | `admin-reverse-turn`: HP and the attacked creature's state |
| Turn and combat pointers: initiative order, active actor, actions and movement used | the Ruleset's `combat` key in `campaign_state` | Restored. A fight started in a reversed turn is gone, and a fight ended in one is running again. | `admin-reverse-turn`: reverses the attack turns and the encounter start |
| The map and lasting zones | the Ruleset's scene and zones values in `campaign_state` | Restored | `admin-reverse-map` (sylvia-app test through `authority`): a moved token and a zone placed in a reversed turn |
| Participants' live data, including the campaign's copy of each Character File baseline (level, class, features) | `participants.data_json`, before values in `participant_updated` consequences | Restored, so a level-up inside a reversed turn is undone with the live values and the two can't disagree. The library's own Character File is never changed by play, so there is nothing to restore there. | `admin-reverse-level-up` (sylvia-app test): a level-up, then a reversal; the baseline and the live values both return |
| Campaign State records: No Ruleset party and world entities, and the Fallback Inventory ledger | `campaign_continuity_records` (`entity`), append-only | Restored by appending each record's payload at the save point, or `retired` if it didn't exist then | `admin-reverse-ruleless` (session): a No Ruleset turn that moves an item and edits a party record |
| Campaign File notes: memories, facts and reveals | `campaign_continuity_records` (`fact`, `reveal`) | Restored. A secret revealed in a reversed turn is unrevealed again; the transcript that showed it is marked reversed. | `admin-reverse-turn`: a memory and a reveal from the reversed turns |
| The current scene and Plan Progress, and through them the chapter cards | `campaign_continuity_records` (`scene`, `plan_progress`); act markers are worked out from them | Restored. A chapter card inside a reversed turn is marked reversed with the rest of the turn. | `admin-reverse-turn`: a scene change and a Plan Progress item |
| A campaign ending choice (Continue adventuring or Finish the story) | the ending's progress records and its evidence | **Refused**: "the campaign's ending was chosen in a later turn; reverse to after it". The player can still have the GM correct things with Set. | sylvia-app test: the refusal and no change |
| A rules update, an added adventure, a Builder-to-GM handoff | `campaign_revisions` rows with an activation, Plan or handoff | **Refused**, naming the update and how many turns back is the earliest allowed (decision 3) | sylvia-app test: the refusal and no change |
| Pending mechanics choices, including a reaction the player is being asked about | `pending_mechanics_actions` | **Refused while one is waiting**: "answer the pending choice first". The GM can't run a turn past an unanswered choice anyway; this covers a choice from an earlier turn. Answered choices (`mechanics_choice_resolutions`) are history: kept, marked. | sylvia-app test: the refusal with a pending choice |
| Action sequences and the action queue | `action_sequence` evidence messages | Steps committed in reversed turns are actions: their effects are restored like any other, and the steps are kept and marked. An unfinished queue composed in a reversed turn is marked `stale`, the status the queue already uses for "the game changed; compose again", so it can't run against restored state. | `admin-reverse-turn`: a paused queue becomes stale |
| The transcript: player messages, narration, NPC speech, dice and result cards, earlier override cards | `agent_session_messages`, `canonical_events` | Kept, marked. Buttons on result cards in reversed turns are disabled. | `admin-reverse-turn` and the browser session |
| Saved thinking and provider continuations (response ids, a Claude Code or Codex session) | `provider_private_records`, `provider_*` evidence | Kept. Thinking stays under its turn, marked reversed. Continuations stay valid, because the GM's ledger is appended to, never rewritten (section 8). | `admin-reverse-turn`: the next GM request after the reversal |
| A narration interruption (Retry) | `narration_interruptions` | Nothing to do: a new player message settles a Retry before the GM's next turn runs, and reversal only runs inside a GM turn. An old settled notice in a reversed turn is marked with it. | covered by the existing stop and resume sessions |
| Effect events on committed actions (#917, Effects lane) | on the committed action, as that lane designs it | Kept, never replayed. The owner collects effects to play only from committed actions newer than the panel's last seen revision (the effect collection in `sylvia-app` `authority/campaign_panels.rs`). A reversal re-commits no old action and records no effect step, so nothing in a reversed turn plays on reopen or redraw. No page flag is needed. If a later change ever re-revisions an old action, the guard goes in that owner filter. Agreed with the Effects lane, 14 Dec. | the browser session: reopen after a reversal plays nothing |
| What a WebUI browser wrote in those turns | the same rows as the desktop: the WebUI is the same player through the same owner | As each row above | as above |
| Character chats | their own files under `character-chats`, outside every campaign | Untouched: a character chat never writes to a campaign | none needed |
| Idempotency records and turn rows | `idempotency_records`, `turns` | Kept. A replayed request returns its old receipt, and old turns stay completed; nothing reopens. | covered by the restore tests |

### Undo

**Undo** on a card applies that one override's before values back, as a new override with
reason kind `correction` and the reason "Undone by the player". It runs like a result card's
button (`direct_actions`, the card-control path), when the GM isn't working. It is refused,
with a message, if a later change has since altered any of the same values. The player can then
ask the GM, who can reverse the turn instead. Undo for a reversal restores what the reversal
replaced.

After an Undo, the GM gets the player-control response it already gets for card buttons
(`SYLVIA_PLAYER_ACTION_RESPONSE_TASK`), with the undone override's label, so it can acknowledge
it.

## 8. What the GM is sent

Everything else in the request stays byte-identical. In particular, the system prompt, the
Ruleset guide, the state blocks and the response format don't change.

1. **One more tool on the list, on every route.** Application tools are declared on every tool
   list, including the deferred-loader route (`tool_loader.rs` keeps the application's own tools
   declared). The definition is about 2 KB, about 500 tokens: the description says when to use
   it (only on an explicit OOC request or a stated correction, never in ordinary play), the two
   path forms, and that values are checked. For scale, the SRD Lite tool list in
   `fc-combat-attack` is 25,187 bytes, so this adds about 8%. The tool list is part of the cached
   prefix, so it costs full price once per campaign after the update, then the cache rate. The PR
   measures the exact bytes.
2. **When used:** the call and its typed reply, as for any tool. The reply carries the label and
   reason, so the following turns see them in the ledger with no extra record.
3. **After a reversal:** the reversed turns stay in the GM's history where they were, because
   the context ledger is append-only and its prefix is cached. The reversal's tool reply says,
   in words, that those turns "did not happen; the campaign was restored to before them; their
   narration remains only as a record". The next `SYLVIA_GM_CAMPAIGN_STATE_UPDATE` carries the
   restored values, as after any change. The ledger contract already tells the model that later
   records supersede earlier ones. Compaction summarises from the same history, so the label is
   in what it reads.
4. **Labelled entries written outside a GM tool call** (a player's Undo; the Repair lane's
   "Repaired with Builder") reach the GM as one application-owned record at their place in the
   history: `SYLVIA_GM_ADMIN_RECORD (application-owned, not player speech): GM admin override
   undone by the player: Ren Durp: HP 9999 → 12.` It is appended, so the prefix is unchanged.

## 9. No Ruleset campaigns

The tool is on the list there too, with the record path only. A No Ruleset campaign has no
Ruleset values, so the Ruleset path is refused with "This campaign has no Ruleset values; use a
campaign_record path".

The GM can already rewrite records through the Campaign File tool. What the override adds is the
label: "give me a flying ship" becomes a labelled override instead of an unmarked record edit.
Reversal and Undo work the same way through continuity records, including the Fallback
Inventory ledger, which is a continuity record (`INVENTORY_RECORD_ID`).

## 10. The labelled history entry, shared with #669

Agreed with the Repair lane on 14 Dec. One typed entry for "this happened outside normal play":

- `LabelledEntry` in `sylvia-domain/src/session.rs`, with `ContentKind::LabelledEntry`
  (`"labelled_entry"`), stored as an ordinary `evidence` session message. Content kinds live in
  the JSON, so there is no schema migration.
- A serde enum tagged by `label`:
  - `admin_override`: `reason_kind`, `reason`, `outcome` (`applied` or `refused`), `action_id`
    (or the continuity operation id), the change lines, and for a reversal the reversed turn ids
    and message range;
  - `builder_repair`: `summary`, `backup_id` and `changed_files` (the Repair lane's fields).
- One card renderer in `session-render.js` and one plain-line function (used by the GM record in
  section 8 and by any text export), both driven by the label.

This lane adds the type, the renderer and the line function in its first implementation PR. The
Repair lane builds on them.

## 11. Recorded sessions and vectors that change

- **Every recording whose GM request lists tools** gains `gm_admin_override` in that list and
  nothing else. They are re-recorded under the #630 procedure in the tool PR, with one diff
  summary: one added tool entry per GM request, and every other pointer unchanged. That is 44
  sessions on each platform today. About 20 vector files in `sylvia-agent` and `sylvia-app` that list the GM's tools
  (listing, tool projection, turn and ledger vectors) change the same way and are re-recorded by
  their procedure, never hand-edited.
- **New sessions** (`crates/sylvia-compare/sessions`), each with save, reopen and export:
  - `admin-override-hp`: an OOC cheat request, the stand-in calls the tool through a
    `[call:gm_admin_override …]` marker, the card appears, then `shutdown`, `relaunch` and a
    campaign export with an import back;
  - `admin-override-refused`: a string where a number belongs, and a path that doesn't exist.
    Both are refused, nothing changes, the refused card appears, and the history survives
    reopen and export;
  - `admin-reverse-turn`: two attack turns, then a reversal of both. HP, combat state and notes
    return to their earlier values, the transcript keeps the reversed turns marked, and this
    survives reopen and export;
  - `admin-reverse-ruleless`: a No Ruleset turn that moves an inventory item and edits a party
    record, then a reversal;
  - an Undo step, in the HP session.
- **New sylvia-app tests through `authority`** for the rows a scripted turn can't reach cheaply:
  the map and zones, a level-up, the ending, rules-update and pending-choice refusals.
- A browser session for the card, the reversed strip and Undo (`tests/*.cjs`), with real
  screenshots in `D:\CodexWork\deliverables\Sylvia-GM\0.5\Admin\`.

## 12. Pull requests

Small, from current main, each "Part of #670" except the last:

1. **This design note.**
2. **The tool and the card.** `gm_admin_override` with `Set` only, its typed arguments and
   reply, the checks in section 4, `LabelledEntry`, the card renderer and the GM line, the
   refused card, the re-recordings, and the `admin-override-hp` and `admin-override-refused`
   sessions.
3. **Save points and reversal.** `ReverseTurns`, the store's restore from before values, every
   row of the table in section 7 with its session or test, the reversed strip and tags, and Undo.
4. **Exports, history and the marker.** The import check for labelled entries, the "Modified"
   tag (if decision 2 is yes), and the product-contract wording, which goes to the coordinator,
   who keeps `docs/product/alpha-launch-contract.md`. Then the live check: a real model, a player
   asking in OOC for a cheat, and the GM using the tool with the right label and reason. "Closes
   #670".

## 13. Product contract

The contract gains a short paragraph under "Player messages and reply presentation":

- the GM may make labelled out-of-rules overrides on an explicit OOC request or a stated
  correction;
- every override is shown, kept, sent to the GM and exported with its label and reason, and
  checked so the save still loads;
- turns can be reversed back to the latest rules update or added adventure, and reversed turns
  stay in the transcript, marked;
- the decisions in section 2 as Daniel settles them.

It also amends one existing sentence. "Stop is not undo" stays true: Stop still doesn't reverse
anything, and reversal is a separate, labelled GM action.

## 14. Not in this item

- Editing the Character File baseline (decision 6).
- A player-side "reverse to here" control (decision 5).
- Overrides by Builder. Builder never writes to a campaign during play. The Repair lane (#669)
  repairs closed campaigns on a copy.
- Reversing across a rules update or an added adventure (decision 3).
