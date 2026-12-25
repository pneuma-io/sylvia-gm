# Builder repairs a damaged saved campaign on a copy

Design for [#669](https://github.com/pneuma-io/sylvia-gm/issues/669). Daniel, 5 Dec 2026:
"whatever is needed for that let's do it for 0.5".

Sections 1 to 5 describe what the player gets. Sections 6 to 10 are for the reviewer.

## 1. In short

- **A damaged campaign offers Fix with Builder.** The offer appears in four places: when a campaign
  won't open, when a rules update refuses it, when a `.sylvia-gm-campaign` file won't import, and on
  the campaign's menu for "it opens, but something is wrong". A campaign damaged badly enough to
  fail Sylvia's startup check no longer stops Sylvia from starting. It's set aside, with the same
  offer.
- **Builder works on a copy and never touches the original.** Sylvia exports the campaign into a
  repair folder inside a new Builder chat. Builder reads and edits those files the way a coding
  agent edits a project. It follows no fixed repair script.
- **Play is paused while a repair is open.** The campaign shows "Builder is repairing this
  campaign", with **Open repair chat** and **Cancel repair**. Cancelling unlocks the campaign and
  changes nothing.
- **Sylvia's own checks decide whether the copy works.** Builder can run **check this copy**
  whenever it likes. The check runs the same admission that importing a campaign runs, then opens
  the copy the way the app opens a campaign. It reports each problem by file, line and field.
- **The player confirms a summary before anything changes.** That summary has Builder's
  plain-words account plus Sylvia's own list of the changed fields. Confirming saves the original
  as a backup, swaps in the repaired copy and adds "Repaired with Builder: <summary>" to the
  campaign history. The GM and the player both see that entry.
- **The original is always kept.** The campaign menu lists the versions its repairs replaced. One
  that opens can be put back, by the same swap in reverse, and the current version is backed up
  first. One that was damaged when it was saved can't be played, so Builder can try repairing it
  again instead.

## 2. What exists today

| Piece | Today | Where |
|---|---|---|
| Fix with Builder | Only for an imported package or Plan that fails its format check. Builder gets an editable copy in `repair-draft/` plus the diagnostics, checks it with `check_import_repair` and publishes it with `publish_import_repair`. | `sylvia-app/src/import_repair.rs`, `import_repair_sessions.rs`; `sylvia-agent/src/builder/submit.rs` (`run_import_repair`); `ruleset-browser.js` (`startImportRepair`) |
| Builder's file tools | `read_file` (with partial reads and a version), `write_file`, `edit_file` (one exact replacement), `search_files` (glob or regex) and `delete_file`. All of them work inside the chat's own workspace and refuse paths outside it. | `sylvia-agent/src/builder/tools/handlers.rs`, `sylvia-app/src/path_guardrail.rs` |
| Portable form | A `.sylvia-gm-campaign` file is a ZIP holding `authority.jsonl` (one `{"table", "row"}` line per row of 42 tables), each package blob, `provider-private.jsonl` (saved thinking and continuations) and `manifest.json` (counts, member hashes, closure index). Recovery validates it and inserts it under the original campaign id. A colliding id is refused. | `sylvia-store/src/campaign_archive.rs`, `export_writer.rs`, `archive_validation.rs`, `recovery_staging.rs`; `sylvia-app/src/authority/portable.rs` |
| Format docs | `get_content_definition` already serves `portable_campaign_export` (v1 and v2). | `sylvia-domain/src/content/definitions/` |
| Damage reports | Archive validation reports a code such as `portable_export_invalid_archive`. The startup verifier reports "Saved campaign records failed an integrity check". Neither says which row or field is wrong. | `archive_validation.rs`, `stored.rs` |
| Purge | One transaction deletes every row of a campaign, then verifies the store. | `sylvia-store/src/purge.rs` |
| Product contract | Builder never writes to a campaign during play. The GM is the only gameplay writer. | contract §4, §4.1 |

## 3. Where the offer appears

| Entry point | What the player sees | What the repair chat starts with |
|---|---|---|
| **The campaign won't open.** Opening it fails: the snapshot, player view, tool catalog or session context refuses, or the rail marks it `unavailable`. | The error card says what failed and offers **Fix with Builder**. | The exact refusal, the precise diagnostics and the version the campaign was last saved with. |
| **A rules update refuses it.** The update preview reports conflicts or unsafe saved values. | Below the conflict list: **Fix with Builder**. | The conflicts, plus the snapshot the player tried to adopt. Here the check also runs that update's preview against the copy. |
| **A campaign file won't import.** Recovering a `.sylvia-gm-campaign` file fails, but the file is a readable ZIP. | The import error offers **Fix with Builder**, as package and Plan imports do today. | The validation refusal. The original file is never changed. |
| **The campaign menu: Fix with Builder…** For a campaign that opens but has something wrong with it. | A short dialog asks what's wrong, then opens the chat. | The player's description as the first message, plus the result of the check run on the fresh copy. |

Each offer says, in one line, that the repair chat may show the campaign's secrets. Builder reads
the whole campaign, including the Plan.

**Sylvia refusing to start ([#920](https://github.com/pneuma-io/sylvia-gm/issues/920)).** The
startup verifier checks the whole database. Today, if one campaign's rows are damaged badly enough
to fail it, Sylvia shows "data unavailable" and doesn't start. That's the worst case this work
exists for, since it's what a bug in an update or the compatibility code would cause. In 0.5:

- **One place decides.** At start-up the store runs its verifiers over everything. If they fail, it
  finds the campaigns that fail on their own, and the rest must pass without them
  (`sylvia_store::set_aside`). Those campaigns are **set aside**: their rows stay as they are and
  every whole-store check leaves them out. While one runs, temporary views named like the saved
  tables hide the damaged campaign's rows from it, so the verifiers themselves didn't change. A
  profile from an older Sylvia is upgraded the same way.
- **The list always shows it.** The card says: "This campaign's saved data is damaged, so it can't be
  opened. Your other campaigns are fine." Every command for the campaign is refused with those
  words, except the ones that repair it, keep a copy of it or delete it. Nothing about it goes to a
  model until the player starts a repair. The repair copy comes from an export of its rows taken
  without the verifier.
- **A damaged or missing package.** If Sylvia ships that exact package, start-up writes it back from
  the installation and nothing is set aside. Otherwise every campaign that uses it is set aside, and
  the card names the package and says that importing it again puts it right. That import brings the
  campaigns back at once.
- **Damage met while Sylvia runs** is decided by the same check. The command that met it then runs
  once more, unless it asks a model, and its reply says that a campaign was set aside. If that
  campaign's story was being told, the reply stops as Stop stops it.
- **Back up all data** holds the damaged campaign's rows as they are and names it.
- No package file is removed while a campaign is set aside, because its repair may need it.
- Tools and tests that open a profile to show it is sound use the strict open
  (`open_for_application_owner`), which a damaged campaign still refuses.

Some damage still stops the start: rows that belong to no campaign, package or import, a broken
database file, and values SQLite's own constraints refuse. The startup message then shows the precise
diagnostic, and the database backup remains the way out. A damaged campaign whose character another
campaign adapted can't be deleted, as before.

## 4. The repair

### The repair copy and the play lock

Starting a repair:

1. Sylvia copies the campaign's rows **exactly as they are saved**, saved thinking and the GM's own
   provider records included, so that the swap loses nothing. Export itself can't be used: it
   checks what it wrote, so it refuses the damaged campaign that needs the repair, and it leaves
   some records out. The copy has an export's form, refuses nothing, lists any value that isn't
   readable text byte for byte beside the rows, and leaves out a package file whose saved bytes are
   missing or damaged, which the check then names. It goes to `campaign-repairs/<campaign_id>/<repair_id>/original.sylvia-gm-campaign`,
   which is owner-private, sits outside the chat workspace and is never edited.
2. It unpacks that file into the new Builder chat's workspace (section 6 gives the layout).
3. It writes the repair record `campaign-repairs/<campaign_id>/repair.json`: the repair id, the
   Builder session, the campaign revision the copy was taken at, the entry point and the
   diagnostics.

While that record exists, the campaign is **locked against play**. The owner refuses GM turns,
WebUI remote players' actions and every other command that changes the campaign, all with the same
plain reason: "Builder is repairing this campaign". Reading, exporting and archiving still work. The lock survives restarts because it's a file, like today's import-repair
receipts.

The lock is not what keeps the repair safe, though. The swap also refuses if the campaign's
revision has moved since the copy was taken. A campaign can have one open repair at a time. Fix
with Builder on a locked campaign reopens the existing repair chat.

For an import that failed there's no campaign yet, so there's no lock and no swap. Sylvia keeps its
own copy of the last file it refused under `campaign-file-repairs/refused/`, because a file picked in
a browser is gone once its import ends. It offers the repair (`campaign_file_repair_offer`) only when
Builder could do something with it: the file opens and its saved rows read, a newer Sylvia didn't
write it, and its campaign isn't already here. The next import replaces the copy and start-up clears
it. An open repair has its own folder, `campaign-file-repairs/<repair_id>/`, laid out like any
other. A copy that passes is imported as a new campaign (`apply_campaign_file_repair`), under the
repair's own identity so that a second Apply finishes a first that was cut short. The file the player
chose is never touched. The campaign gets no history entry: the GM's context starts fresh with every
import, so nothing the GM remembers can disagree with the repaired rows.

Parts of a file whose bytes no longer read are left out, not refused: a package file is named by the
check, and private records that are lost are reported in the proposal (`private_records_unreadable`).
Any repair may use a package file that Sylvia's own library holds whole in place of one its original
copy lacks, since a package file is fixed by its hash.

### Builder's tools

Builder gets an ordinary capable agent's tools, copied from how Claude Code and OpenCode give an
agent files (read, search, edit, write, list):

- **The existing file tools, over the repair folder only.** In a repair chat the workspace *is* the
  repair folder, so the existing guardrail is the sandbox and needs no new path rules. Listing
  happens through `search_files` with a glob, as now.
- **`get_content_definition`** for `portable_campaign_export`, and for any other format the copy
  holds (Plan, Character File, package runtime).
- **The Ruleset's files, to read.** Each package in the copy is unpacked under `packages/` as a
  reference: its runtime, state schema and declarations.
- **`check_campaign_repair`** (no arguments) runs the full check described below and returns
  `passes` or the precise problems.
- **`propose_campaign_repair { summary }`** runs the check. If it passes, the player sees the review
  card. It never swaps anything; only the player's confirmation does.

- **`drop_private_records { rows }`**, used only when the check reports a problem in the GM's
  saved thinking or provider continuations (see below).

There are no limits beyond the sandbox, Sylvia's own admission and the usual Builder turn rules: no
step cap, no file cap and no list of fields Builder may touch. A package file Builder edits under
`packages/` isn't used, because packages are fixed by their hash. The check reports each changed,
added or removed file there as a `repair_package_file_changed` problem, and points at the lock rows
as the thing to change instead.

### The GM's private records stay out of the workspace

`provider-private.jsonl` holds the GM's saved thinking and its provider continuations. It stays
beside the original export, outside Builder's workspace, for two reasons:

- Builder may run on a different provider from the GM, and the workspace is what Builder reads, so
  putting the file there could send one provider's private state to another.
- Continuations are signed provider data, so a hand edit can't repair one anyway.

The pack step reattaches the file, so the swap loses nothing.

The GM's native provider records and request journal are saved among a chat's messages, so they are
rows of the copy. The folder shows each as the stub an export for sharing holds, and the pack puts
the original back. One that is itself damaged stays a stub in the repaired campaign. Evidence that
doesn't read and no longer says what kind it is counts as one: a record cut off before its kind can
hold what the GM was sent, so Builder isn't shown it, and the change list says that message changed.

If the check finds a problem in those records, it lists every damaged row, not just the first, by
its line and its key (session, attempt, order) where the row reads, and offers one remedy:
dropping them. Builder asks for that with `drop_private_records`, and Sylvia removes the named rows
from its copy of the file. Builder never edits them. The review card's change list shows the drop
in plain words: "The GM's saved thinking for 3 earlier turns is removed".

What dropping costs: the player loses those turns' saved Thinking in the chat. On its next turn the
GM starts from the campaign's history rather than its provider continuation, the same as after a
provider switch. No story, state or rules result is lost.

### Check this copy

The check does what the app would do with the copy:

1. **Pack** the folder back into a `.sylvia-gm-campaign` archive. Sylvia recomputes the manifest's
   hashes, counts and closure index, so Builder never maintains a hash. Package blobs come from the
   original export, or from the installed library when the repaired lock points at an installed
   package the copy didn't hold.
2. **Validate** the archive exactly as importing a campaign would.
3. **Recover** it into a disposable store in a temporary folder. That runs the store's own
   startup verifier. The folder is `<storage>/.repair-checks/<12 hex>-<purpose>`, short and
   outside the repair folder, because SQLite's file names must fit Windows' 260 characters. The
   check removes it when it ends, however it ends, and start-up clears any a crash left, so
   nothing of a campaign's stays there and deleting a campaign needn't know about it.
4. **Open** it there as the app opens a campaign: the desktop snapshot, the player view, the tool
   catalog, every participant's character state against its Ruleset state schema, and the GM's
   session context (what every turn reads before the model is asked). When the entry point was a
   rules update, what is saved is also held against the named snapshot, with the same rules that
   update's preview uses. Only saved data counts: how the two versions of the packages differ
   isn't something a repair can change, and neither is a turn the player has still to finish. A
   snapshot deleted since is skipped, because it can't be adopted. Saved data the packages don't
   accept is listed together, each at its row. A draft Builder is still making has no Ruleset yet, so the
   app only lists it and opens it in Builder's interview: its check runs admission and the
   library's read, and stops there.

Each problem comes back as a typed diagnostic: file, line, field path, code, message and guidance.
For example: `authority/campaign_state.jsonl` line 14, `$.row.value_json.hit_points`, "expected an
integer, found \"twelve\"". Getting that precision is real work: today's validators refuse with a
code or a generic message (section 7).

### Review, swap and backup

When `propose_campaign_repair` passes, the chat shows a **review card**:

- Builder's summary, in its own words.
- Sylvia's change list, worked out from the copy itself (Builder can't misreport it), in plain
  words: "Character state, Mira: hit points "twelve" → 12", "Package lock: SRD Lite now pinned to
  0.3.32 (was a missing version)", "Message 212: changed in 1 place". The values before and after are
  shown only for the campaign's settings and the party's characters. Every other record may hold what
  the Game Master keeps from the player, so the list only says that it changes and in how many places.
- **Repair campaign** and **Not yet**.

**Repair campaign** asks the owner to apply the repair. The owner reruns the whole check (it
doesn't trust Builder's earlier run, and the archive it packs must be the one the review showed:
`propose_campaign_repair` saves the packed archive's SHA-256 in the repair folder's
`proposal.json`, and a copy changed after it is refused with "propose it again"). Then:

1. **Backup.** `original.sylvia-gm-campaign`, written when the repair started, is the **repair
   backup**, already in its final place. Its SHA-256 was recorded in the repair record then; the
   apply checks it still matches and flushes the file and its folder to disk before anything else
   changes.
2. **Swap.** One store transaction (`AuthorityStore::swap_campaign`):
   - confirms the campaign's revision still equals the one it had when the version being replaced
     was copied (else `campaign_repair_stale`);
   - installs the `f5_campaign_repair_v1` schema extension the first time any repair runs on this
     profile (below);
   - deletes the campaign's rows (the purge's row deletion, without its package reclamation) and
     inserts the repaired archive's rows (the recovery's insertion);
   - advances the revision from the copy's N to N+1 (a backup's N can be lower than the revision of
     the campaign it replaces, since a campaign holds one row for each of its revisions), recording the repair as a lifecycle operation of kind
     `repair_campaign` (its row in `campaign_operations` is the **receipt**, and its payload names
     the backup), a lifecycle transition and a `campaign_revisions` row whose cause is that
     operation;
   - adds the history entry (section 5);
   - runs the store verifiers (exact schema identity, stored rows, packages, the F5 checks,
     continuity) and commits.

   If any part fails before the commit, it rolls back and the original stays exactly as it was,
   the extension included. A commit whose acknowledgement is lost is resolved from the receipt.
3. **Unlock.** Removes the repair record, which unlocks the campaign, then the packed archive and
   the check's scratch folder. The chat is archived, read-only, as a record of what was done.

**The repair extension.** `repair_campaign` is a new lifecycle kind, and the store's `CHECK` lists
name every kind, so the first repair on a profile rebuilds two tables to admit it:
`campaign_operations` (the kind joins the ones whose operation may have no turn basis, so a draft
can be repaired) and `campaign_lifecycle_transitions`. The SQL is `sql/ext_repair_v1.sql`; its
row in `authority_schema_extensions` follows the recovery extension, as the purge row does. A
profile that has never been repaired keeps its schema byte for byte, and its exports are unchanged.
The extended schema is the store's `Known::RepairEffort` state. An export from a repaired profile
lists the extension in its migration provenance, and recovering it installs the extension in the
receiving profile first. 0.4.2 refuses both (see "Older Sylvia GM" below).

**Drafts are repairable.** An unbound draft, in a player's words, is a campaign Builder is still
making: its first interview isn't finished, so no Ruleset is chosen yet and play hasn't started.
It can still hold real Builder work (answers, sources, notes), so the repair doesn't refuse it.
Its repair works as any other's; the operation simply has no turn basis, which the extension
allows.

**The GM's context after a repair.** A session open before the repair must not carry on from what
the GM was sent before it. The repair's operation id joins the GM context's owner fields
(`repair_operation_id`, only when the campaign has been repaired, so unrepaired campaigns' requests
stay byte-identical). The context id, and so the context ledger's epoch, changes, and the next GM
request starts a new journal from the repaired campaign: the ledger records `epoch_changed` and
sends the history whole. `context_ledger_vectors.rs` tests that a ledger which was continuing its
journal starts again when only the context id changes.

**Interrupted applies.** The repair record is the lock, and it's removed only after the swap
commits, so:

- an apply cut short before the swap leaves the original as it was and still locked; Apply again
  runs it from the start;
- an apply cut short after the swap commits leaves a repaired campaign that is still locked. The
  next start-up finds the receipt and finishes the unlock (`finish_applied_repairs`), and Apply
  does the same if it's pressed first. The repair chat shows the interrupted state
  (`repair_state: "apply_interrupted"`) so the player knows to press it.

**Check scratch.** The apply's own check uses `<storage>/.repair-checks/<12 hex>-apply`, beside
Builder's `-chat` (section 4, "Check this copy"); like every check, it removes its folder when it
ends.

**Older Sylvia GM.** 0.4.2 doesn't know the repair extension. It refuses to start on a profile that
has had a repair, and to import an export from one, changes nothing, and says that a newer Sylvia GM
made it.

**Taking turns.** Starting, applying and cancelling a campaign's repair take one lane
(`repair_lane`), so a Cancel pressed during an apply waits for it instead of removing the backup it
is about to need. Cancel reads the receipt first: a repair whose swap committed can't be cancelled,
so Cancel only unlocks it and keeps the backup.

### Restoring the original

The campaign menu's **Repair backups** lists the versions that repairs and restores replaced, newest
first. Each says when it was made, what replaced it ("before the repair: <summary>", "before you went
back to the version of <date>"), its size on disk, and what can be done with it. Backups stay until the
player deletes them there or purges the campaign. Deleting one asks first and says it can't be undone;
the campaign and its other backups stay as they are.

**Most backups are damaged.** The version a repair replaces is usually the damaged one, and swapping
that in would turn a campaign that works into one that can't be opened. So a backup goes back only if it
passes the check a repaired copy must pass (admission, then opening it), run in a disposable store each
time the list is shown and again at the press. One function answers both (`check_backup`), so what is
offered is what is accepted:

- **Ready**: **Restore** is offered. A backup that passed when it was listed and fails at the press is
  refused with the sentence below, and the campaign stays as it is.
- **Damaged**: **Repair this version again** is offered instead, with "This version was damaged when it
  was saved, so it can't be played as it is. Builder can try repairing it again. Your campaign stays as
  it is until you apply the repair."
- **Unchecked**: the check itself couldn't run, on a full disk say. Neither is said of it.

**Restore** copies the campaign as it is into a new backup, then swaps the chosen one in and writes the
history entry "Restored from the backup made before a Builder repair", in the one transaction of any
repair. It is refused while Builder is repairing the campaign or a reply is still being written in it.

**Repair this version again** (`RepairEntry::Backup`) is a repair whose copy is the backup rather than
the campaign. The campaign is locked and copied when it starts, that copy (`current.sylvia-gm-campaign`)
is what becomes the new backup when the repair is applied, and until then the campaign isn't touched.
The backup it started from stays in the list. Nothing of a damaged backup is sent to a model before the
player starts such a repair.

**A backup's folder** holds the copy and `backup.json`: when it was made, what replaced it, the copy's
file name, hash and revision. The record is written as `pending-backup.json` before the swap and renamed
after the commit, which needs no disk space. A folder without `backup.json` is a repair or restore that
was cut short. Start-up, the list, and every start and restore settle those from the swap's receipt
(`settle_backups`): one whose swap committed becomes a backup, and one whose swap didn't is removed. That
happens before any further swap, which could take the receipt away with the rows it replaces.

**The page after a restore.** A restore can lower the campaign's revision, and the page ignores panels
older than the ones it has. So the screens must load the campaign afresh after a restore.

### What an abandoned or failed repair leaves

- **Cancel repair** (on the campaign or in the chat), or archiving or deleting the repair chat,
  deletes the repair record, the unused original export and the copy in the chat's workspace. The
  campaign unlocks unchanged. An archived chat remains as an ordinary Builder chat, whose repair
  tools say the repair is over if it is restored. While Builder is working in the chat, Cancel, Archive and Apply
  change nothing and say to stop it first. If Sylvia closes between the two steps, start-up ends any
  repair whose chat is archived or gone.
- A start that fails part-way, on a full disk for example, removes its copy and its chat and leaves
  the campaign unlocked. If Sylvia closes part-way through a start, start-up does the same.
- A check that never passes changes nothing. The player can cancel at any time.
- A swap that fails rolls back. The campaign stays locked with the repair still open, so the player
  can try again or cancel.
- If Sylvia closes in the middle of a repair, the repair record keeps the lock. The repair resumes
  when the chat is opened, or ends with Cancel.
- Deleting (purging) a campaign deletes its repair folder, backups included, since each backup is
  a full export with the GM's private records. Cancel deletes the open repair's own folder.

## 5. The history entry

"Repaired with Builder: <summary>" uses the labelled-entry mechanism that the GM admin override
work (#670) adds, so a repair and an admin override show up the same way. The two lanes agreed it
on 14 Dec:

- The type is `LabelledEntry` in `sylvia-domain/src/session.rs`, with
  `ContentKind::LabelledEntry = "labelled_entry"`. It's a serde enum tagged by `label`. This lane's
  variant is `BuilderRepair { summary, backup_id, changed_files: Vec<String> }`. #670 owns the
  type, the card frame in `session-render.js` and the GM-context line format. This lane adds only
  its label's wording.
- It's stored as an ordinary `evidence` message in the campaign's top-level session for the
  current writer: the DM session, or the campaign's other top-level session when it has none.
  Content kinds live in JSON rather than the SQL `CHECK` list, so it needs no schema migration, and `canonical_events`
  doesn't change.
- The player's chat shows it as a labelled card. The GM's context gets it as one
  application-owned line (not player speech) at its place in the history.

The swap writes the entry in the same transaction as the repaired rows, so the entry exists if and
only if the repair does.

**What the GM is sent.** A repaired campaign's GM context gains one line, the history entry, and
starts a new context epoch (section 4). Other campaigns' GM requests stay byte-identical.

## 6. The repair folder

```
manifest.json                 as exported; the check regenerates it, so edits here are ignored (the check says so)
authority/<table>.jsonl       one {"table","row"} line per row, in export order, one file per table
packages/<id>@<version>/…     each package's files, unpacked to read; the check uses the hash-pinned blobs
```

The folder departs from Export's layout in two ways, both so that it reads like files a person
would edit:

- **One file per table.** One file holding every row of 42 tables is too big to read whole, and
  harder to search, than a file per table. The pack step joins the files in table order.
- **JSON columns are written as nested JSON when that's lossless.** A `*_json` column
  (`value_json`, `content_json`, `payload_json` and so on) holds JSON inside a JSON string.
  Double-escaped text like that is where an agent's exact-replacement edit most often fails. On
  unpack, a column whose string parses and re-encodes to exactly the same bytes is written as
  nested JSON. Anything that doesn't round-trip byte for byte stays a string, which is itself a
  sign that the column is the damage. The pack step re-encodes nested values canonically.

The pack writes every line that reads as a row of a known table in that table's canonical form,
so Builder's spacing and key order never matter. Only a line that doesn't read as a row is kept as
it is, for admission to refuse where it is. A damaged original whose only fault was a line's form
is fixed with no edit, so the proposal also counts the records the pack rewrote without changing
what they hold, and the review says so in one line: "3 saved records were rewritten in the standard
form; their contents are the same". A repair that fixed something never reads as no change.

An unchanged folder made from a valid archive packs back into byte-identical authority content,
and a test checks it. Sylvia's
change list reads inside these columns anyway, so this doesn't add a second format to keep in step.
If decoding turns out to make repairs worse in the scripted or live checks, I'll bring the case to
the coordinator and we'll go back to strings.

`provider-private.jsonl` isn't in the folder (section 4).

## 7. Precise diagnostics

This is the largest new piece. Both validators refuse without saying where:

- **Archive validation** (`archive_validation.rs`): every non-coded failure is
  `portable_export_invalid_archive`.
- **The stored verifier** (`stored.rs`, `stored_campaigns.rs`, `f5.rs`, `stored_sessions.rs`): "Saved
  campaign records failed an integrity check".

A refusal carries a typed `RecordDiagnostic` (`sylvia_base::CodedError::record`): table, row key,
the campaign id when the row belongs to one campaign, column, an optional JSON path, and the
archive line for an archive refusal. The campaign id is what lets startup set a campaign
aside (#920). The record is never serialized, so the refusal's message, code and reply are
unchanged and recordings don't move. Checks attach it where they hold the row: the archive
validator per `authority.jsonl` line and for the package roots, locks and candidates of its graph
checks; the stored verifier per campaign, per session and per row of the campaign's state,
participants, events, actions, mutations and consequences. An inner check's record wins and an
outer one fills in what it left out, so a JSON column's decoder names the column, its loop the row
and the campaign pass the campaign. A failure the store reports as a fault rather than a refusal
carries none. The repair check places the record at its file, line and column in the folder.

The open checks in step 4 (the snapshot, the state schema) already give field paths through the
domain errors' `RulesetDiagnostic`s. The check keeps those diagnostics.

## 8. Typed boundary

New tool arguments and replies are serde types parsed at the boundary, following the pattern the
Simplify lane (#916) publishes:

- `CheckCampaignRepair {}` → `CampaignRepairCheck { status: Passes | Fails, problems: Vec<ReportedProblem>, checks_run: Vec<CheckStage> }`, each problem at its file, line, column and JSON path where known
- `ProposeCampaignRepair { summary: String }` → `CampaignRepairProposal { summary, ..CampaignRepairCheck, changes: Vec<RepairChange> }`, where `success` says whether it was proposed and `changes` lists each added, removed or changed row by table and key (with the changed columns)
- `DropPrivateRecords { lines: Vec<u64> }` → `DroppedPrivateRecords { dropped: Vec<DroppedRecord { line, key }>, ..CampaignRepairCheck }`: all the lines or none, then a fresh check. Lines are the private records file's, as each problem's `remedy` names them, because a damaged row may not read well enough to give its key

The new owner commands are `start_campaign_repair`, `cancel_campaign_repair`,
`campaign_repair_review`, `apply_campaign_repair`, `list_repair_backups` and
`restore_repair_backup`. Each has typed params and replies. The repair record and the entry point
are serde types too: `RepairEntry { OpenFailed, RulesUpdate { snapshot }, ImportFailed, Menu { description } }`.
The repair has more than two states (open, proposed, applied, cancelled), so it gets an enum with
its table of allowed moves (AGENTS.md "Code").

## 9. Product contract wording

For the coordinator to put in `docs/product/alpha-launch-contract.md` §4.1, after the
imported-content Fix with Builder paragraph:

> A saved campaign that won't open, fails a rules update or fails its checks offers **Fix with
> Builder**, as does the campaign menu. Builder repairs a copy in an independent repair chat, with
> ordinary file tools over that copy and Sylvia's diagnostics. The campaign is locked against play
> while the repair is open. Sylvia's own admission and opening checks decide whether the copy is
> usable. The player confirms a plain-words summary of the changes before Sylvia replaces the
> campaign. The original is kept as a backup that the player can restore, and the campaign history
> records the repair. Builder never writes to a campaign during play, and a cancelled or failed
> repair changes nothing. Applying a repair is one recorded change to the campaign: it either
> happens whole or not at all, and if Sylvia closes partway the next start finishes or undoes it.
> The GM picks up the repaired campaign from its next reply, rather than continuing from what it
> was told before. Campaigns still being made with Builder can be repaired too. Backups are full
> copies of the campaign, GM-only records included: each shows its size and date, can be deleted
> on its own, and is deleted with its campaign. A profile or export that has been repaired needs
> this version of Sylvia GM or later; an older version says it was made by a newer one.

§4's "Builder is not a competing campaign writer" still holds. A repair can only be applied to a
campaign that is locked, and only by the player's confirmation.

## 10. Pull requests and acceptance

| # | PR | Checks |
|---|---|---|
| 1 | This design note | docs index |
| 2 | The repair copy: unpack, pack and `check_repair_folder` in `sylvia-app/src/campaign_repair.rs`, beside `import_repair.rs`. It comes first because the damaged cases in PR 3 are measured through it. | unchanged folder packs byte-identical; the three acceptance damages fail the check |
| 3 | Precise diagnostics from archive validation and the stored verifier (section 7), mapped to the folder's file, line and field | each damaged case gives the expected file, line and path; `sessions` unchanged |
| 4a | Start, cancel and the play lock: `start_campaign_repair` and `cancel_campaign_repair`, and the owner's `writes` mark on campaign-changing methods | owner tests: lock refuses play, cancel unlocks unchanged, restart keeps lock |
| 4b | The Builder repair chat's tools and instructions: `check_campaign_repair` and `propose_campaign_repair`, with the change list | agent tests: each tool's typed reply and refusals; app tests: the change list and each problem's place |
| 4c | `drop_private_records`: private-record diagnostics that name the rows, and the drop | store and agent tests: a damaged private row is named; dropping it passes the check |
| 4d | The pack's one rule: every row in its table's canonical form; edits under `packages/` reported; blobs streamed rather than held in memory; the rewritten-record count in the proposal | app tests: a spacing or key-order edit passes; a non-canonical original is rewritten with no edit and counted; an object in a JSON column shows as changed; package file edits are reported |
| 5 | Review, swap, backup, history entry and restore | fault tests: failure at each swap step leaves the original; stale revision refused; restore round-trips |
| 6 | Start with a damaged campaign set aside (#920) | store tests: one damaged campaign starts the rest; shared-table damage still refuses with the diagnostic |
| 7 | The screens: offers on the four entry points and the set-aside card, locked banner, review card, Repair backups | `frontend`, `browser`; real screenshots |
| 8 | Scripted acceptance sessions, then the live check | new recorded sessions |

**Acceptance, from #669:**

- Three scripted sessions, each through the public path: a scripted Builder repairs (a) a broken
  state value, (b) a broken package lock and (c) a truncated history entry. In each, the repaired
  campaign passes admission and opens, and its original backup restores.
- A failed repair and an abandoned repair leave the campaign byte-identical: the same export
  before and after.
- A store with one campaign damaged so badly that it fails the startup check starts normally,
  with that campaign set aside and repairable (#920).
- One live check with an Opus-class model on a campaign broken in a way none of the scripts cover,
  using the coordinator's sign-in.
- The contract wording above, added by the coordinator.
