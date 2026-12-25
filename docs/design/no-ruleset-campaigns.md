# No Ruleset campaigns with real structure

Design for [#571](https://github.com/pneuma-io/sylvia-gm/issues/571). Daniel decided on 6 Dec 2026
that it goes in 0.4.2 and that a significant change to the flow is fine.

> "No Ruleset" means no deterministic combat or mechanics engine. The model decides what happens,
> can adjust when the player comments out of character, and play stays freeform. It does **not**
> mean no structure: the campaign database tracks characters, locations, items and so on as
> generic records, a Campaign Plan gives the story coherence, the interview sets up a Player
> Character and companions, and generic panels show the records.

Sections 1 to 6 are the product parts for Daniel. Sections 7 to 10 are for the reviewer.

## 1. In short

- **The interview gets the same shape as a ruleset campaign's, minus the mechanics.** After
  choosing No Ruleset, the player chooses or makes a Campaign Plan (which carries its own world),
  then a Player Character and companions from character cards, then boundaries and requests.
- **The setup is saved as records in the campaign database,** not only as chat. The Player
  Character and companions become character records, the Plan's people, places and items become
  records too, and each record keeps both structured fields (name, where they are, what they
  carry) and free-text notes ("Steve resented Carmine's decision about the bridge in Act 2").
- **The GM already has the tools to read and change these records.** No new tool is needed: the
  Campaign File update the GM uses every turn already creates and updates records, adds notes,
  sets the scene and moves items. The GM's guide is updated to use them for the party and for
  notes, and to adjust when the player speaks out of character.
- **The GM opens a scene from the saved setup,** instead of asking who you are playing.
- **Two new panels, Party and World,** show what the player character knows: the party, people,
  places and items, each with its notes. The existing Inventory panel stays.
- **0.4.1 campaigns keep working.** They open and play as before, their panels show the records
  their GM has already written, and their GM is asked once to record the Player Character and
  companions from the story so far.
- **Ruleset campaigns (SRD Lite, Trigger Discipline) don't change.**

## 2. What exists today

Most of what Daniel described is already in Sylvia; it just isn't reached by a No Ruleset
campaign made through the interview.

| Piece | Today | Where |
|---|---|---|
| Interview | No Ruleset skips Setting, Plan and party: five steps (Ruleset, name, boundaries and preferences, requests, review). | `sylvia-app/src/authority/guided.rs` (`next_guided_question`, the required-step filter in `bind_guided_campaign_basis`); `campaign-construction.js` (`constructionSections`) |
| Plan | The Start seeds a Markdown-only sandbox Plan that tells the GM to ask the player for the character and opening when they are missing. That is the out-of-character setup questioning in #571. | `sylvia-owner/src/commands/campaigns/guided.rs` (`no_ruleset_plan`) |
| No Ruleset Plans | A structured Plan with null Ruleset and Setting bindings is already a supported format. It carries its own world in `initial_state.entities` (people, places, items addressed as `entities/<id>`), is validated at handoff, and its entities are seeded as Campaign State when the Plan is accepted. Builder's Campaign Plan skill already knows how to write one. Nothing in the interview offers it. | `sylvia-domain/src/no_ruleset_plan.rs`; `sylvia-store/src/continuity.rs` (`seed_initial_state`); `app-data/skills/build_campaign_plan/SKILL.md` |
| Records | The SQLite table `campaign_continuity_records` holds every campaign's entities (people, places, groups, objects with free attributes), facts (notes, with a category and the entities they are about), the current scene, reveals and Plan Progress, append-only with history. Exports, reopening and sequels already carry it. | `sylvia-store/sql/m09_campaign_state_continuity.sql` |
| GM tools | Every No Ruleset turn already offers `update_campaign_file` with `record_entity`, `record_memory`, `update_scene` and `update_inventory` (the rules-neutral Fallback Inventory), plus `update_plan_progress` and `reveal_secret` when the Plan is structured. `search_campaign_knowledge` and `read_campaign_reference` read them back. | `sylvia-app/src/authority/turn_reads.rs` (`campaign_narrative_options`); `sylvia-agent/src/stateless_mcp/listing_texts.json` |
| GM guide | The No Ruleset guide (PR #52) bans mechanics, asks for story judgment, and already asks the GM to record people, places, items and memories. It says nothing about the party, notes about a person, or out-of-character adjustments. | `sylvia-app/src/ruleless_play.rs` (`RULELESS_GM_GUIDE`) |
| Character cards | Universal character cards (`character_profile` v1 and v2) have no stats: name, summary, identity, biography (description, personality, appearance, voice, history), relationships, dialogue examples, lore and assets. Builder can make and save one; cards can be imported. For a Ruleset they need a Builder adaptation into a Ruleset character. | `sylvia-app/src/character_profiles.rs` |
| Panels | Panels come from a Ruleset package. A No Ruleset campaign gets one built-in panel, the generic Inventory. | `sylvia-app/src/authority/campaign_panels.rs`, `campaign_inventory.rs` |

## 3. The flow

### Interview steps

| # | Step | Ruleset campaign | No Ruleset campaign (new) |
|---|---|---|---|
| 1 | Ruleset | chosen | **No Ruleset** chosen |
| 2 | Setting | chosen | not shown: the Plan carries its world (see below) |
| 3 | Plan | chosen or made in Builder | **chosen or made in Builder** (No Ruleset Plans only) |
| 4 | Plan questions | if the Plan has them | **if the Plan has them** |
| 5 | Name | suggested from the Plan | **suggested from the Plan** |
| 6 | Party | Player Character and companions | **Player Character and companions from character cards** |
| 7 | Boundaries and preferences | yes | yes |
| 8 | Specific requests | yes | yes |
| 9 | Review | yes | yes, now listing Plan, Player Character and companions |

**Setting.** A No Ruleset campaign has no Setting package. Its world (people, places, items,
groups, secrets) lives inside its No Ruleset Plan, which is the format Sylvia already has. So
"choose a Setting" is choosing the Plan whose world you want, and "make a Setting" is making that
Plan in Builder. A separate rules-free Setting package would need changes across the package
library, and gives the player nothing the Plan's world doesn't, so this design doesn't add one
(decision D1).

**Plan step.** The list offers:
- **Create New Campaign Plan** opens an **independent** Builder chat, as a Ruleset Interview's
  Plan button does. Its launch evidence says `no_ruleset_plan: true`, and Builder's prompt then
  tells it to write a No Ruleset Plan with its world in the chat's own workspace
  (`campaign-plan.json` and `campaign-plan.md`), as the Plan skill's "No Ruleset Plans" section
  describes, rather than publishing a Ruleset Plan. The player then returns to the Interview and
  chooses **The Campaign Plan made in Builder** (`{"plan_id": null, "plan_mode": "builder"}`).
  The owner finds the Interview's latest such chat and validates its Plan with the No Ruleset
  Plan validator before accepting the answer, so a Plan that wouldn't start is refused there and
  not at Begin.
  (#719 first made this a Builder subflow linked to the Draft. The live check found that Builder
  can't take a turn there: a campaign-bound Builder turn needs the campaign's turn and package
  lock, which a Draft doesn't have before Begin.)
- **Open story (no prepared Plan)** lets the GM improvise from the requests, as today, but with
  the party saved and no out-of-character setup questions. It keeps a quick start possible
  without a Builder chat (decision D2).

- **A saved No Ruleset Plan** ([#718](https://github.com/pneuma-io/sylvia-gm/issues/718), PR 5b):
  each reusable Plan in the library whose Ruleset and Setting bindings are both null, labelled
  "Saved copy …" as ruleset campaigns label theirs. Its answer is
  `{"plan_id": null, "plan_mode": "saved", "saved_plan_id": "<artifact id>"}`: `plan_id` names
  a Ruleset's Plan, and the owner refuses one without its Ruleset. It can be deleted from the
  step like any saved Plan.

**Saved No Ruleset Plans in the library (#718).** A No Ruleset Plan has no packages, so it is
saved in the reusable library's snapshot-free record format (format 2, no setup). The library
validates it as a No Ruleset Plan: null bindings, the empty package closure, and its own world.
That holds wherever a saved Plan is read: the creation catalogue, the Start, and the library's
own reads with no validator. A Plan file (`.sylvia-gm-plan`) carries the Plan's package snapshot,
so a No Ruleset Plan isn't exported as one yet ([#740](https://github.com/pneuma-io/sylvia-gm/issues/740)):
Export is hidden for it, and the owner refuses it with a clear message. Saving a made No Ruleset
Plan as a reusable copy follows in PR 5c; an independent Builder Plan chat with no Ruleset or
Setting is part of #722.

**Party step.**
- **Player Character** (required): choose a character card, create one in Builder, or type a name
  and a short description. A typed character becomes a simple record with no card behind it.
- **Companions** (optional, up to the Plan's limit; 0 to 5 when the Plan sets none): choose
  character cards, or create one in Builder.
- **No adaptation.** A card is used as it is, because it has no stats to fit to a Ruleset.
  Creating a card uses Builder's existing character card tools in an independent Builder chat,
  and the new card appears in the list when it is saved.
- A card can't be both the Player Character and a companion.
- The built-in starter characters (#573 / #703) are SRD Lite characters with stats, so they
  aren't offered for No Ruleset.

**Which Interview a No Ruleset answer selects.** The interview's No Ruleset answer is now
`{"candidate_id": null, "setup": "structured"}`, which selects the steps above. The 0.4.1 answer,
`{"candidate_id": null}`, keeps the old five steps on the owner protocol. The owner refuses an
answer to any step but the current one, so changing the order for every No Ruleset answer would
break each existing client and recorded session mid-interview.

**Drafts started in 0.4.1.** When the player resumes a No Ruleset Draft whose saved Ruleset
answer has the old shape, the frontend answers the Ruleset step again in the new shape. The
owner already accepts a new answer to an answered step, and asks the Plan step next. The Draft's
saved name, boundaries and requests are restored into the form as the player steps through,
so nothing typed is lost.

### Ready to Begin and the handoff

The Start reads the Plan choice and the party from the Interview's saved answers:
- **A Plan made in Builder** is read from its chat's workspace again, validated again, and its
  files (`campaign-plan.json`, `campaign-plan.md`) are copied into the Draft's workspace; a
  name the chat lacks is removed from the Draft. The latest edit in the chat is what starts. The
  basis records the chat and the Plan's content hash (`no_ruleset_builder_plan`). The handoff
  validates it a third time and seeds its world as records (existing code).
- **A saved No Ruleset Plan** (#718) is loaded from the library and checked again as a No
  Ruleset Plan, then copied into the Draft's workspace at the Start and handled the same way.
  The construction basis records its artifact id and content hash
  (`no_ruleset_saved_plan`), so an interrupted Start resumes only with the same Plan.
- **Open story** seeds the Markdown sandbox Plan, rewritten so it no longer tells the GM to ask
  for the character or the opening. If Builder wrote a Plan into the workspace and the player
  then chose Open story instead, that Plan is replaced, so its world is not seeded.
- The party is checked against the Plan the player chose, whichever it is.
- **The party** is resolved at the Start from the selected cards into record payloads, saved in
  the Draft's construction basis (so the handoff reads exactly what the player confirmed, even if
  a card is later edited or deleted), and seeded as records at the handoff in the same
  transaction as the Plan's world.

The GM's opening then has the Plan's premise, tone, opening direction and starting location, and
the party records in its context, so it opens a scene.

## 4. The record model

**Decision: reuse `campaign_continuity_records`. No new tables and no schema migration.**

Why:
- It is already the campaign's generic, rules-neutral world state ("Campaign State" in
  `CONTEXT.md`). Records have stable identities, history, visibility (player-known or
  GM-private) and `known_by`.
- Exports, reopening, sequels, recovery, purge and the store verifier already handle it.
- The GM already writes it every turn through tools that are in the fixed tool list.
- A second record store would duplicate all of that, and split "what is true now" in two.

Generic JSON documents (entity `attributes`) give the structured fields Daniel described. Facts
give the free-text notes.

### Records

| Kind of thing | Record | `entity_kind` | Structured fields (`attributes`), by convention | Notes |
|---|---|---|---|---|
| Player Character | entity | `player_character` | `summary`, `pronouns`, `aliases`, `description`, `personality`, `appearance`, `voice`, `history`, `location`, `carrying` (a list), `condition`, `source_card` | facts with `subjects: [<id>]` |
| Companion | entity | `companion` | as above, plus `relationship_to_party` | facts |
| Other people and creatures | entity | `person`, `creature` | `description`, `location`, `allegiance`, `status`, ... | facts |
| Places | entity | `place` | `description`, `region`, `connections` (a list), `status` | facts |
| Items | entity | `object` | `description`, `purpose`, `location` or holder, limits (the guide already asks for these) | facts |
| Groups and factions | entity | `group` | `description`, `goals`, `members` (a list), `standing` | facts |
| Who carries what, in quantities | the Fallback Inventory ledger (existing) | — | holdings with owner and holder | — |
| Current scene | scene (existing) | — | summary, location | — |

Field names are a convention the guide gives the GM, not a schema: `attributes` stays free JSON,
so the GM can add what the story needs. The panels show any field.

**Notes** are facts (`record_memory`) whose `subjects` list the records they are about, with a
category (`relationship`, `decision`, `promise`, `consequence`, `discovery`, `continuity`). One
note can be about several records ("Steve resented Carmine's decision", subjects Steve and
Carmine). The GM corrects a note by rewriting it under the same `fact_id`, and history keeps the
earlier text.

### The party records the Start creates

For each party member, at the handoff:
- one entity: a stable id (`pc-<slug>`, `companion-<slug>`, made unique), the card's name,
  `entity_kind` `player_character` or `companion`, the card's fields copied into `attributes`
  (empty ones left out), `source_card` (`{artifact_id, content_sha256}`) when it came from a card,
  `visibility: player_known`, `known_by: ["player"]`, origin `accepted_initial_state`;
- one `relationship` note per card relationship, about that member.

The card's dialogue examples and assets are not copied into the record: they are for writing the
character's voice, and copying them would bloat Campaign State. They stay readable to the GM
through the record's `source_card` (section 5). The card's lorebook comes in only when the player
keeps it ticked in the party step, as private records of its own
(`docs/reference/character-card-import.md`, Lorebooks).

A typed Player Character becomes the same entity with `name` and `description` only.

## 5. The GM

### Tools: no new tool

Daniel's list maps onto the Campaign File update the GM already calls each turn:

| Daniel's verb | Existing call |
|---|---|
| create a character, place or item | `record_entity` with a new `entity_id` |
| update one (where they are, what they carry) | `record_entity` with the same `entity_id` and the complete current `attributes` |
| add a note | `record_memory` with `subjects` |
| move an item | `update_inventory` transfer (quantities), or the item's `location` / a person's `carrying` |
| read them | `search_campaign_knowledge`, `read_campaign_reference` (`campaign_state`, a record id) |

So the fixed tool list, the deferred loader and the context ledger don't change for this item:
no tool is added, renamed or re-described. Ruleset campaigns get exactly the tool text they get
now.

One read is added. `read_campaign_reference` with `source: campaign_state` and a party record's
id returns the record as now; with `path: <record id>/card` it returns the source card (the
saved copy from the Start's construction basis), without the settings of another app an
imported card keeps, and without its lorebook where the Start says which lorebooks the player chose. It is the same tool and the same `source` enum,
so the tool list is unchanged; guide paragraph 1 tells the GM the path exists. (If the reviewer
prefers, this can wait: section 4's copied fields already carry what the GM needs to play the
character.)

### Context

The GM's fresh context gains one block for a No Ruleset campaign that has party records:
**`party`**, listing each `player_character` and `companion` record's id, name, kind, `summary`,
`pronouns` and `location`, with "read the record for detail". The memory selector already brings
in other relevant records and notes each turn, and a party member's notes are ranked with them.
The block is player-safe by construction (party records are player-known). Campaigns without
party records get no block, so their context is unchanged apart from the guide.

### Guide

`RULELESS_GM_GUIDE` gains short paragraphs (the mechanics ban and the mechanics check stay
exactly as they are):
1. **The party:** the Player Character and companions are the `player_character` and `companion`
   records. Keep their `location`, `carrying` and `condition` current, and play companions from
   their record and notes. Read `<record id>/card` for a member's full character card.
2. **Notes:** record reminders about people, places and items as notes with `subjects`, one note
   per lasting truth, and rewrite the same note when it changes.
2a. **What the player knows** (added by PR 6 after the live check): the Plan's people, places and
   items start GM-private. When the Player Character meets or learns of one, record it again as
   `player_known`, so it appears in the World panel and its speech carries its name; keep what
   they haven't learned in GM-private notes. In the live check, without this, the GM never
   revealed a Plan record: a named harbourmaster stayed "Unknown speaker" and the World panel
   listed no people.
3. **Out-of-character comments:** when the player comments out of character to change direction,
   tone or a decided outcome, acknowledge it briefly, adjust, and update the affected records.
4. **The opening:** open a scene from the Plan and the party records. Don't ask the player to set
   up the character, world or opening out of character.
5. **One-time capture, only while the campaign has no `player_character` record** (0.4.1 and
   earlier campaigns): record the Player Character and any companions from the story so far, as
   `player_character` and `companion` records, in the next Campaign File update.

Paragraph 5 is added by `ruleless_gm_guide` only when the condition holds, so new campaigns never
see it, and an old campaign stops seeing it once its GM has recorded the Player Character.

### Outcomes stay the model's call

Nothing here resolves an action. Records are memory, not rules: no record field is a statistic
or gates an action, and the mechanics check on held replies is unchanged.

## 6. Panels

Two new built-in panels, shown only in No Ruleset campaigns (a campaign with an empty package
lock), from one new built-in renderer, `campaign_records`:

- **Party:** the Player Character first, then companions. Each card shows name, summary and
  location, expands to every attribute (lists as lists), and lists that member's notes.
- **World:** People, Places, Items, Groups and Other as sections (or tabs at narrow widths), with
  a filter box. Each entry shows name and a short description, and expands to its attributes and
  notes. A **Notes** section at the end lists player-known notes that aren't about any record.

The existing **Inventory** panel stays as it is.

**Privacy:** both panels show only `player_known` records and notes, as the Inventory panel
already does. GM-private records, Plan secrets and unrevealed names never reach the panel
projection. A record's notes are filtered on their own visibility, so a public person can have a
private note the player doesn't see.

**Look:** the neutral PanelSystem look in both themes, docked by default like the Inventory
panel. They update when the campaign revision changes, like other panels. Before/after
screenshots in both themes go in the PR and in
`D:\CodexWork\deliverables\Sylvia-GM\0.4.2 Fixes\No Ruleset\`.

## 7. Existing campaigns

- **0.4.1 and earlier No Ruleset campaigns** open and play with no data migration. Their Plan is
  the old Markdown sandbox Plan, which stays as it is (rewriting an accepted Plan would change
  campaign history).
- **Their panels show what their GM already recorded.** The 0.4.1 guide already told the GM to
  record people, places and items, so most have records to show. Any person-type record shows
  under People.
- **The party is captured once** through guide paragraph 5: their GM records the Player Character
  and companions from the story so far in its next update. Until then the Party panel says "Your
  party will appear here once the Game Master records it." No owner code guesses the party from
  chat (decision D3).
- **Ruleset campaigns** see no change: the new panels, the context block and the guide are gated
  on an empty package lock, and the interview's ruleset path is untouched.

## 8. Recorded sessions and vectors that change

Every one is re-recorded under the #630 procedure (`docs/rust-port/comparison-tool.md`), with a
reviewed diff summary in the PR that changes it. Expected, to be confirmed by running `check` in
each PR:

| Change | What moves | Sessions and vectors |
|---|---|---|
| Guide paragraphs 1–5 (PR 4) | the GM guide text in every No Ruleset model request | of the 20 sessions that start a No Ruleset campaign, those that reach a GM request: `admin-commands`, `compact`, `fail-retry`, `gm-stops`, `lease-grace`, `ledger-fixed-reopen`, `ledger-fixed-turn`, `opening-retry`, `reopen`, `retry-stop`, `ruleless-turn`, `session-reads`, `start-heartbeat`, `stop-redirect`, `stream-leases`, `submit-refusals`, `tool-arguments-invalid`, `turn-refusals`, `update-gates` and `webui-exports`, on Windows and Linux; vectors that embed the guide (`content_reads`, `turn_reads`, `opening_messages_vectors` and others found by a search for the guide's first line) |
| New panels (PR 5) | `campaign_panels` replies for No Ruleset campaigns | sessions above that read panels; `campaign-panels` only if it uses a No Ruleset campaign |
| Interview steps (PR 2) | the step order, only for the new `"setup": "structured"` answer | none expected: the 0.4.1 answer keeps its steps, so the recorded sessions and interview vectors that send it don't move. New owner tests and frontend tests cover the structured order |
| The rewritten Open story Plan (PR 3) | seeded Plan text and model requests | only sessions that start with the new Start form; the old form (no Plan choice, no party) is kept byte for byte for protocol compatibility, so the 20 sessions above don't move for this reason |

The guide change is one paragraph block repeated in many requests, so its diff summary is written
once and referenced per session. Interview vectors whose subject is 0.4.1 parity (section
"Re-recording a behaviour vector") are not re-recorded: if one encodes the No Ruleset step order,
the PR moves it to a "what ships now" test and says so.

## 9. Pull requests

Each is small, has its own checks (the affected crates' tests, then `check.sh` complete on Windows
and the Linux complete run on boat.dev), and says "Part of #571" except the last.

| PR | Contents | Owns |
|---|---|---|
| **1. Design** (this) | This document and its index row. | `docs/design/no-ruleset-campaigns.md`, `docs/INDEX.md` |
| **2. Interview steps** | Owner: the structured No Ruleset step order (`plan`, `participants`) and its required steps; a `plan` Builder chat for a No Ruleset Draft (made independent in PR 6a), its Plan validated when chosen and at the Start. Frontend: the No Ruleset Plan step (Create new, Open story), the party step from cards (choose, create in Builder, type), the review lines, and moving a 0.4.1 Draft onto the structured flow. | `sylvia-app` `authority/guided.rs`; `sylvia-owner` `commands/campaigns/guided.rs`; `campaign-construction.js`, `campaign-actions.js`, `app.html` |
| **3. Start, party records and opening** | Owner: the No Ruleset Start with a Plan choice and party (cards resolved into record payloads in the construction basis); the rewritten Open story Plan; party seeding at the handoff beside `seed_initial_state`; the `/card` read. | `sylvia-owner` `commands/campaigns/guided.rs`; `sylvia-store` `guided_finalize.rs`, `continuity.rs`; `sylvia-domain` `no_ruleset_plan.rs` |
| **4. GM guide and context** | Guide paragraphs 1–5 (5 conditional), the `party` context block; re-recordings. | `sylvia-app` `ruleless_play.rs`; `sylvia-agent` `provider_session/context.rs` |
| **5. Panels** | `campaign_records` projection (player-known records and notes) and renderer; Party and World panels; screenshots. | `sylvia-app` `authority/campaign_panels.rs`, a new `campaign_records.rs`; `game-panels.js`, a new `campaign-records.js` (added to `app.html`, `panel.html`, `webui-data-files.json`, `APP_PARTS`) |
| **5b. Saved No Ruleset Plans: the library** (#718) | A reusable-Plan variant for null bindings (no package snapshot); the catalogue lists No Ruleset Plans; the Start copies a chosen one into the Draft's workspace. | `sylvia-app` `reusable_plans.rs`; `sylvia-owner` `commands/campaigns/guided.rs`; `campaign-construction.js` |
| **5c. Saved No Ruleset Plans: saving** (#718) | "Save as reusable Plan" from a No Ruleset Draft whose Plan subflow made a Plan: a retitled copy, its world and GM-only secrets kept and the player boundary lines removed, saved with no snapshot. The independent Builder Plan chat with no Ruleset or Setting moved to [#722](https://github.com/pneuma-io/sylvia-gm/issues/722) (the one-prompt Builder flow needs it). | `sylvia-app` `reusable_plans.rs`; `sylvia-owner` `commands/campaigns/library.rs`; `campaign-construction.js` |
| **6a. The Plan chat, independent** | Found by the live check: Builder could not take a turn in the Draft-bound Plan subflow. The Plan chat becomes an independent Builder chat (`builder_launch_context.no_ruleset_plan`); the Plan step takes its workspace Plan when the player chooses it, validated then and at the Start, which copies it into the Draft. Session `no-ruleset-plan-chat` drives the chat with the stand-in model. | `sylvia-store` `interview_navigation.rs`; `sylvia-app` `authority/guided.rs`; `sylvia-agent` `builder/prompt.rs`, `builder_texts.json`; `sylvia-owner` `commands/campaigns/guided.rs`; `campaign-construction.js` |
| **6. Live check, closes #571** | A No Ruleset campaign through the real interview, a few turns with a real model, screenshots of the panels and of the GM using records and notes, in both themes. Any fixes it finds. "Closes #571". | — |

Order: 2 and 3 can be reviewed apart but land in order; 4 and 5 are independent of each other; 5b and 5c follow 5 and come before the live check.

**Shared files.** `campaign-construction.js` is also edited by Engine actions #291 (part F) and by
B4 (#703, starter companions). PR 2 builds on #703 once it merges, and its frontend edits are
agreed with both threads first. `context.rs` and `guided_finalize.rs` are checked against lane
owners in `review.md` section 8 before PR 3 and PR 4 start. Lane B's #636 rename is rebased over
when it lands.

## 10. Decisions by Daniel

Daniel decided all three on 6 Dec 2026, as this design proposed.

- **D1. Setting for No Ruleset.** Decided by Daniel, 6 Dec: the world lives in the No Ruleset
  Plan, chosen or made with it in Builder; no separate rules-free Setting package in 0.4.2.
- **D2. Keep "Open story (no prepared Plan)"?** Decided by Daniel, 6 Dec: yes, so a new player
  can start quickly; the party is still saved, the GM still records the world, and nobody is
  asked setup questions out of character. The alternative was to require a Plan, which would mean
  a Builder chat before every first No Ruleset campaign until bundled No Ruleset Plans exist.
- **D3. 0.4.1 campaigns.** Decided by Daniel, 6 Dec: no migration; their GM records the party
  once from the story so far (guide paragraph 5). The alternative was to start them with an empty
  Party panel.

## 11. Not in this item

- Bundled No Ruleset Plans (content work).
- Rules-free Setting packages (D1).
- Offering SRD Lite starter characters without their stats.
- Editing records by hand from the panels: the panels are read-only, and the player changes
  things through play or an out-of-character comment. (#670's admin overrides would cover this
  in 0.5.)
