# The comparison tool

`sylvia-compare` runs one scripted session against an owner executable and records everything
an outside observer can see:

1. **Replies:** every reply on the owner's command protocol.
2. **Model requests:** every request the owner sends to the model, captured by a stand-in
   model service built into the tool: method, path, the headers in the order received (the
   `Authorization` value left out; `authorised` says whether it was the stand-in key), the
   body parsed, and `body_encoding`, the name of the JSON formatting that reproduces the
   body's bytes exactly (`other` when none does, `none` for no body). No real model, key or
   network is used.
3. **Database:** every table of the SQLite database after the owner exits, plus schema and
   pragmas. Stored JSON is parsed (`$json`), and the tool records as `$encoding` the name of
   the JSON formatting that reproduces the stored text exactly (`canonical` for Sylvia's hashed
   canonical JSON).
4. **Files:** every file left in the data folder. Small text files whole, others by SHA-256,
   JSON-lines logs as parsed lines.

A recording made from the frozen Python owner is the reference. The Rust owner must produce
the same recording, apart from what the session declares may differ.

Each run gets a fresh data folder and an empty user profile (`USERPROFILE`, `HOME`, `APPDATA`,
`LOCALAPPDATA` and the `XDG_*` folders point inside the work folder), so it never reads or
writes the real profile and both owners start from the same nothing.

## Commands

```
# Record a reference from the Python owner: only in a v0.4.1 checkout with its uv environment
# (the Python source left main with 0.4.2; the recordings here stay the reference)
sylvia-compare record --session crates/sylvia-compare/sessions/startup.session.json \
    --out <folder> --owner <repo>/.venv/Scripts/python.exe \
    --arg -B --arg -m --arg sylvia_gm.interfaces.owner_process

# Check the Rust owner against a reference (exit 0 same, 1 different, 2 could not run)
sylvia-compare check --session crates/sylvia-compare/sessions/startup.session.json \
    --reference crates/sylvia-compare/recordings/windows/startup.recording.json \
    --owner target/debug/sylvia-gm-owner.exe

# Compare two recordings that already exist
sylvia-compare diff --session <session file> <reference recording> <candidate recording>

# List what changed across several recordings, such as those the checks above left
sylvia-compare groups --session crates/sylvia-compare/sessions \
    --reference crates/sylvia-compare/recordings/windows <work folder>/candidate.recording.json...
```

`--limit N` sets how many differences are printed (default 40). `--work <folder>` keeps a
check's data folder somewhere you choose; it must not exist yet. On Linux the Python owner is
`.venv/bin/python`. Without a Python reference, `record` takes the Rust owner
(`--owner target/debug/sylvia-gm-owner`) for a new session, whose recording is then reviewed by
hand like any test expectation.

Recordings are per platform, in `recordings/windows` and `recordings/linux`, because paths,
credential protection and a few platform facts differ. Record a reference on the platform it
will be checked on.

### Kinds of difference

`check` and `diff` give every difference a kind, print the most visible kinds first, and name the
rules each campaign played on. The kinds, in that order:

| Kind | What changed |
|---|---|
| in a reply | what the player's app is told |
| in a request to the model | what the Game Master's model is sent |
| in the run itself | error output, exit code, the journal's verdict |
| in saved data | a campaign or setting in the database |
| in a file | a file in the data folder |
| in the installed rules | the installed packages' own tables |
| identifiers only | a hash or generated id, in any place but the installed rules |

`check.sh --part sessions` ends a failed run with `groups`: the sessions sorted by their most
visible kind, the rules their campaigns played on, and each change once with the sessions that
have it. List positions and identifiers are left out of a change's place, and a list of plain values
that gained or lost an item is one change, not one for every item that moved. Once a session
differs, its files are compared by path, and a JSON file by its values.

A kind changes nothing about passing: any difference still fails its session. "Identifiers only"
means the two values differ in nothing else. It doesn't say the thing they name is unchanged; that
shows as its own difference where the recording holds it. A hash that stands for content the
recording leaves out (a summarised table, a large file) is a change of that content.

## Sessions

A session is a JSON file in `crates/sylvia-compare/sessions`:

```json
{
  "name": "ruleless-turn",
  "description": "What the session covers, in one sentence.",
  "standin": true,
  "summarise_tables": ["^package_", "^packages$"],
  "steps": [
    {"method": "model_choices", "expect_ok": true,
     "save": {"provider_id": "/result/0/provider_id"}},
    {"method": "create_guided_campaign_draft", "params": {"provider_id": "${provider_id}"}},
    {"method": "submit_session_input", "id": "turn", "background": true, "params": {}},
    {"method": "interrupt_stream", "params": {}},
    {"await": "turn"},
    {"method": "shutdown"}
  ],
  "rules": {}
}
```

- `standin` starts the stand-in model service and defines `${standin_url}`, `${standin_key}`
  and `${standin_model}`. It speaks Chat Completions, OpenAI Responses, Anthropic Messages and
  Gemini `generateContent`, telling them apart by the request path, so a session picks the wire
  with the connection's `transport`. Each request is read as a Chat Completions exchange and
  answered by the same script (the markers below) in its own wire format
  (`crates/sylvia-compare/src/standin_wires.rs`). The `loader-turn-*` sessions play the tool
  loader on each of the other three (#117).
- `save` keeps a value from a reply (a JSON pointer into the whole reply) under a name.
  `${name}` in later params is replaced by it. A string that is exactly one placeholder takes
  the saved value's own type.
- `expect_ok` stops the session when a step's outcome is not the expected one. Leave it out
  to record whatever happens, including errors: error codes and messages are behaviour.
- `background` sends a request without waiting; a later `{"await": "<id>"}` collects its
  reply. Use it for Stop, interruption and anything else that needs two requests in flight.
- `attach` (`{"campaign_id": ..., "attempt_id": ...}`, placeholders allowed) keeps that narration
  stream attached while a foreground step's reply is awaited, as the renderer does while a turn
  runs: `stream_heartbeat` every 2 s, and `reconnect_stream` if an established attachment's
  heartbeat is refused. The heartbeats are not recorded. Give it to every GM turn that is not
  testing the leases themselves: without it, a turn that runs past the owner's 120 s initial
  attachment lease on a loaded machine is disconnected and its narration refused.
- `summarise_tables` records matching tables as a row count and one hash of their rows. Use
  it for bulk content another session already records in full. `startup` records the installed
  package tables in full; other sessions summarise them.
- `standin_narration` (session): `fixed` (default) narrates as below; `journey` answers
  "The Game Master answers: " and the player's message without its markers, as the Stop and
  resume fixtures do, so a recording shows which message each reply answered.
- `standin_usage` (session): `measured` makes the stand-in report about one prompt token per four request bytes, as a real server would, so Sylvia's learned token estimate (and so its fit check and compaction) behaves as in play. Unset, every answer reports 10 prompt tokens. A player message carrying `[full-context:<n>]` makes the first request answering it report `n` prompt tokens, as a server that cut the prompt to fit an `n`-token window does.
- `{"standin": "wait_held"}` waits until the stand-in holds one more request than earlier
  `wait_held` steps waited for: the owner is then inside that model stream. Use it between a
  background `[hold]` or `[late]` message and the Stop or read that needs it running, instead
  of polling the owner.
- `{"standin": "release"}` lets every `[late]` request being held answer.
- `{"sleep_s": <seconds>}` waits, so a stream lease's real timer can run out (the 15 s
  attachment lease, the 30 s disconnect grace). The step is recorded with its length.
- `{"hold_saves_s": <seconds>}` keeps the owner's database from being written to for that long
  (a second connection holds the write lock), so the next command that saves takes that long.
  The step returns at once; use it before a `background` command to have a slow one of the
  application's own under way.
- `{"relaunch": true}` starts the owner again on the same data folder, for reopen. It must
  follow a `shutdown` step. The step records the previous launch's exit code and the new
  launch's ready message; the database and files are dumped once, after the last launch.
- `"retry_while": ["<error code>", ...]` (per step, foreground owner requests only) sends the
  request again, every 100 ms until `timeout_s` has passed, while it is refused with one of those
  codes. Only the last reply is recorded; a step still refused that way when `timeout_s` runs
  out fails the recording, so the retried refusal is never recorded. Use it only for a step
  that must wait until work the owner runs after an earlier reply has finished, and whose
  reference reply is a different refusal, so every machine records the same answer. Its one
  use: `campaign-sequels` step 46 waits out `campaign_work_in_progress` after the ending turn,
  then records `stale_revision`.
- `timeout_s` (per step, default 300) and `ready_timeout_s` (default 600) bound the waits.
- `record_stderr` (session): the owner's stderr goes to a file in the work folder instead of the
  terminal, and its lines are recorded as the recording's `stderr` (`startup-failure` checks the fixed
  startup-failure text). Off by default, so other recordings are unchanged.
- `must_not_contain` (session): strings, with placeholders filled in, that must reach nothing the
  owner kept or printed: its stderr and every file under the work folder are searched (as is and
  JSON-escaped), and the recording's `must_not_contain` says `absent` or `present` for each. Replies
  are not searched (`diagnostics-injection`).
- `seed_files` (session): files or folders written under the work folder before the first launch (`{"path": "data/...", "text"|"json"|"copy_from"|"directory": ...}`; `copy_from` copies a checkout file, relative to the checkout root, byte for byte, and `"base64_into": "<name>"` with it keeps the bytes as `${<name>}` in standard base64, for a step that sends an archive inline; `json` is written in Python's canonical encoding). `${work}`, `${data_root}` and `${app_root}` (an empty `app` folder beside the data folder) may be used.
- `launch` (session): extra launch-envelope fields, such as the desktop's `desktop_update_context`. A `relaunch` step may give its own `launch` and its own `seed`, written before the owner starts again.
- `env` (session): environment variables for the owner under test, Python's and Rust's alike, such as a named tool list: `{"NAME": "value"}`, text only. They are set after the tool's own profile folders (`USERPROFILE`, `HOME`, `APPDATA`, `LOCALAPPDATA` and the four `XDG_*` folders), which a session may not set, and a variable `--env` also sets is refused, so a run can't differ from its session file unseen. A session with `env` records it, in name order, as the recording's top-level `env`, so a check against a recording made with other values fails; a session without `env` records nothing, and its recordings are unchanged. Unless `--env` or the session names a tool list, the owner gets `SYLVIA_GM_TOOL_LIST` empty, which reads as unset, so a session runs on its route's production tool list, the one a player gets with nothing set, whatever the shell has set (differences D43); it is not recorded.
- `tool_list_reason` (session): one line saying why the session's `env` names `SYLVIA_GM_TOOL_LIST`. Required when it does and refused when it does not, so a session leaves the production list only for a stated reason.
- A launch the owner refuses (its first reply is not `ok`, or it exits without one) is recorded with that reply (or `null`) and the owner's exit code; only a `relaunch` may follow it. A `shutdown` the owner refuses does not close the session.
- End with `shutdown`, so the database is closed cleanly before it is dumped.

Use identities the session chooses (`operation_id`, `message_id`, `attempt_id`): Sylvia
derives campaign and session identities from them, so they come out the same on every run.

## What may differ

Two runs of the same Python owner already differ in a few places. Those, and only those, are
declared as rules. The built-in defaults cover wall-clock times, measured durations, the
random identities of diagnostics records, the context ledger's journal identities (below) and
the stand-in's port in a model request's `Host` header. A session adds its own under `rules`:

```json
"rules": {
  "ignore_keys": ["elapsed_ms"],
  "alias": [{"name": "inference", "pattern": "inference-[0-9a-f]{32}",
             "keys": ["message_id", "inference_id"]}],
  "scrub": [{"pattern": "data: [A-Za-z0-9+/=]{40,}", "with": "data: <protected credential>"}],
  "volatile_files": ["^diagnostics/"]
}
```

- `ignore_keys`: the value under these keys is not compared; the key must still be present.
  `parent/key` limits it to a `key` directly inside an object stored under `parent`, so
  `activity_timing/revision` ignores a stopped turn's progress counter without hiding
  campaign revisions.
- `alias`: a run-specific identifier. Each distinct match becomes `<name:1>`, `<name:2>` in
  order of first appearance, so both runs must still agree on which identifier appears where.
  Always give `keys`, so an alias cannot hide a wrong hash stored under another key.
- `scrub`: text replaced by a fixed word. A session's own scrub rules are also applied when a
  recording is written, so a protected credential never reaches the repository. The work
  folder still holds the raw data; never commit a work folder.
- `volatile_files`: files that must exist but whose content is not compared.
- `optional_files`: files left out of the comparison entirely, present or not. Only for a file whose presence changes nothing a player or a report sees. The built-in defaults list `diagnostics/runtime.pending.jsonl` for every session: the diagnostics writer stages each snapshot there and renames it into place, and shutdown waits ten seconds at most for the last write, so a stuck disk can leave the staging file behind in any session (#886); the next start then reads the lines from it.
- Files are listed by path. After the rules are applied they are ordered again by the
  normalised path, so an aliased identifier in a path (a new campaign's folder) cannot reorder
  them between runs.
- `ignore_pointers`: exact JSON pointers into the recording, for the rare single value. A
  pointer may name an object member or an array item (one header's value is
  `/model_requests/<n>/headers/<i>/1`).
- `ignore_headers_row_8`: the one rule that covers a Rust difference rather than a Python run
  difference, because `ledger/port-differences.md` row 8 agrees it: the HTTP client's own request headers
  (Python's OpenAI SDK and httpx send `User-Agent: AsyncOpenAI/Python ...` or `python-httpx/...`,
  `Accept-Encoding`, `Connection` and `X-Stainless-*`; the Rust client sends
  `User-Agent: SylviaGM/<version>` and none of the others). List exactly row 8's names:
  `"ignore_headers_row_8": ["User-Agent", "Accept-Encoding", "Connection", "X-Stainless-*"]`.
  Each listed name is dropped, name and value, from every `model_requests` entry's `headers`
  on both recordings; names compare case-insensitively and a trailing `*` is a prefix. Every
  other header is still compared, in order. `check` and `diff` print
  `rules: ignore_headers_row_8 dropped N header(s) from M model request(s)` whenever it drops
  any. Never list a header row 8 does not name, and never use it as a blanket header ignore: a
  new header difference must still show, and goes to the manager as a new row first.
- `header_name_case_row_40`: `true` for differences row 40 (header name case). The Rust
  client writes request header names in lowercase (hyper's HTTP/1.1 writer), and Python writes
  them as given; HTTP names are case-insensitive (RFC 9110 §5.1). Every `model_requests`
  entry's header *names* are lowercased on both recordings. Values and order are still
  compared exactly. `check` and `diff` print
  `rules: header_name_case_row_40 compared N header name(s) in M model request(s) without case`
  whenever it changes any.

**The product version.** Every recording was made from the Python reference, whose version is
0.4.1 (`diff::REFERENCE_VERSION`); the Rust owner reports its own (`CARGO_PKG_VERSION`, 0.4.2 from
the 0.4.2 release). `check` and `diff` take the owner's version from `--owner-version` (default:
this build's) and, when it differs, map it back to the reference's in the candidate under the keys
that carry it and nowhere else: `app_version`, `build_version` and `current_version`, and
`version` only in an object that also has `release_channel` or `build_version`, in JSON text too
(a support report). They print `rules: product_version mapped N value(s) from <owner> to 0.4.1`.
A session sends the owner's version where Python's host sent its own as `${owner_version}`
(`desktop-update*`'s `host.version` and launch context); `record` sends the reference's version,
and every recording keeps step parameters with `${owner_version}` written as 0.4.1, so a later
owner is asked the same question without a recorded difference. The 0.4.1-era `check.sh
--record-python` passed `--owner-version 0.4.1` for its Python re-check. Vectors map the same way where a test
compares a version string (OpenCode's `User-Agent`); the desktop update's vectors instead run
with `sylvia-owner`'s test-only `reference-version` feature, which pins the update's running
version to 0.4.1 (check.sh's target/faults build).

Local diagnostics aggregates matching outcomes per wall-clock minute, so two error replies
share one `diagnostic_id` only when both land in the same minute. A run that crosses a minute
boundary between them gives the later reply a fresh identity, in Python too. So the built-in
defaults ignore `diagnostic_id`'s value everywhere (its presence is still compared), and no
session needs to declare it; `sylvia-owner`'s diagnostics tests cover the sharing itself.

Every Game Master turn runs the context ledger (differences D43), which saves a journal record
per request with fresh `uuid4` identities: the record's `journal_record_id`, its session
message's `wire-journal-…` `message_id`, and the `inference-…` identity a journaled reply's
native reference keeps (`response_id`). The built-in defaults alias all three. The record's
`head` and `previous_head` hash those identities, so their values are ignored; instead the
recording's top-level `journal_chain` (present only when the run saved a journal) says, worked
out on the run before any `scrub`, how many records there are and which links are broken: for
each session, epoch and generation, the first record must extend the generation's starting
head, each later one the head before it, and each `head` must be the hash of its entries
(`sylvia_compare::journal_chain`, its hash pinned to Python's). That verdict is compared exactly,
so a broken chain fails the session.

**How to find the rules for a new session:** record it from Python twice and `diff` the two
recordings. Whatever differs between two Python runs is what a rule may cover. Add the
narrowest rule that makes Python agree with itself, and nothing more. Never add a rule to make
the Rust owner pass. Then `check` the reference against the Python owner at least five more
times on each platform before calling it reproducible: a race that hits one run in three
(how far a stopped reply got) is easily missed by two. `crates/sylvia-compare/reproduce.sh` in a
`v0.4.1` checkout does that.

Everything else is compared exactly, including the order of object keys and whether a number
is an integer or a float.

### Formatting names: what players see, not how Python wrote it

The formatting names a recording keeps (`body_encoding`, `$encoding`) say which set of
`json.dumps` options would write a text: `canonical`, `wire`, `compact_unicode`, `default`,
`indent2` and so on. Only `canonical` text is hashed (package identities and locks, payload
hashes, action idempotency, the dice seed); the others are spacing and escaping that no player
sees. So the built-in defaults compare them like this:

- `body_encoding` (a model request's or a WebUI response's JSON body) is not compared. The key
  must still be there, and the parsed `body` beside it is compared exactly. A model request's
  `Content-Length` header is still compared, so a change in the byte length the model is sent
  still shows.
- `$encoding` (a stored JSON value) is compared only as canonical or not: `canonical` stays,
  and every other name becomes `<not canonical>` on both sides. A value stored as canonical
  text must still be canonical, and a value stored otherwise must not have become canonical.
  The parsed `$json` beside it is compared exactly.

A session can list more such keys under `canonical_only`, but none needs to. Every recording
made before this rule stays valid as it is: nothing was re-recorded for it.

## Re-recording a session

The recordings in `recordings/windows` and `recordings/linux` were made from the Python 0.4.1
owner, and stay the reference. A session is re-recorded only when a pull request changes what
players, package authors or the model can see on purpose, and only like this:

1. **Record from the Rust owner** on each platform the session is recorded for, from the pull
   request's commit:
   `sylvia-compare record --session <session file> --out <folder> --owner target/debug/sylvia-gm-owner --owner-version <this build's version>`
   (the host, or the test owner `target/fixed-ids/debug/sylvia-gm-owner`, built with
   `--features fixed-ids,session-updates`, for the sessions `check.sh` runs that way: those that
   set `SYLVIA_GM_FIXED_IDS` or `SYLVIA_GM_SESSION_UPDATES`). With
   `--owner-version`, the owner is sent its own version as `${owner_version}`, and `record`
   maps the version it reports back to 0.4.1 under the same keys `check` maps, so the new
   recording is checked like the old one.
2. **Diff it against the 0.4.1 reference:**
   `sylvia-compare diff --session <session file> recordings/<platform>/<name>.recording.json <folder>/<name>.recording.json --limit 1000`.
3. **Put the diff summary in the pull request description**, per session and platform: every
   pointer that changed, with the old and new value (shortened where long), and which line of
   `differences.md` or which issue makes it intended. Name the commit whose recording it
   replaces (the last commit that changed the file: `git log -1 --format=%H -- <recording>`).
   The 0.4.1 reference stays in git history at that commit.
4. **The reviewer confirms every difference is one the pull request intends.** A difference
   nobody can explain is a bug in the change, not a reason to re-record.
5. Commit the new recording in the same pull request, and check it reproduces: `check` it
   against the Rust owner at least twice more on each platform.

Never re-record to make a session pass, never re-record a session the pull request doesn't
mean to change, and never add a rule instead of re-recording: rules cover only what differs
between two runs of the same owner (above), plus the agreed rows named in them.

## Re-recording a behaviour vector

The vectors under `crates/*/tests/vectors` hold the frozen Python 0.4.1's answers. Many were
recorded on the content Sylvia ships (SRD Lite, the Campaign Plans, the Severed Lands Setting),
so a change to that content changes what some of them expect. They fall into two kinds, and the
test file says which.

**Parity on 0.4.1's inputs: never re-recorded.** A test whose subject is the Rust port
(archives, materializers, Plan and package validation, saved data, rules updates) reads the
content 0.4.1 shipped from `tests/fixtures/shipped-0.4.1/`, a byte copy of that tree, rather than
the live one. Its Python records stay the 0.4.1 reference. A content change can't move them,
and nothing may rewrite them. If such a test fails after a content change, it is still reading
the live tree: point it at the copy instead.

**What ships now: re-recorded with the change.** A test whose subject is the current shipped
content reads the live tree: what the model is shown of a tool, the content catalogue, the ready
campaigns, the bundled archives. When a pull request changes that content on purpose, its
expected values are re-recorded, only like this:

1. **Re-record from the pull request's commit**:
   `SYLVIA_RERECORD_VECTORS=1 cargo test -p <crate> --test <test file>`. The test writes Rust's
   result in place of the recorded one, in the same file and format. `docs/rust-port/check.sh`
   and `cargo xtask check-release` refuse to run while the variable is set, and an ordinary run
   never writes anything.
2. **Diff it**: `git diff -- <vector file>`.
3. **Put the diff summary in the pull request description**, per vector file: every value that
   changed, with the old and new value (shortened where long), and why the pull request changes
   it. Name the commit whose vector it replaces (`git log -1 --format=%H -- <vector file>`), so
   the 0.4.1 record stays findable in history.
4. **The reviewer confirms every difference is one the pull request intends.**
5. Run the test again without the variable. It must pass on the committed vector.

Never re-record to make a test pass, never re-record a vector the pull request doesn't mean to
change, and never re-record a parity test.

## WebUI host sessions

A session with `"webui": true` tests the WebUI host instead of the owner. `--owner` names the host
program (`target/debug/sylvia-gm`, or Python's `-m sylvia_gm.main`), which the tool starts with
`--webui --data-root <data> --port 0`; the host starts its own owner. `"webui_remote": {"origin",
"key"}` starts it in private HTTPS mode instead, with a key file and a fixed free port.

Each step is an `http` request, sent on its own connection by a small HTTP/1.1 client, so a
session can send what a browser never would:

```json
{"http": {"method": "POST", "path": "/api/command",
          "headers": [["Origin", "${origin}"], ["X-Sylvia-WebUI", "1"], ["Cookie", "${cookie}"]],
          "json": {"id": "a", "method": "application_info"}}}
```

- `headers` go out in order, after `Host` (unless named, or `no_host` is set). `Content-Length`
  or chunked framing, and `Connection: close`, are added.
- The body is one of `json`, `text`, `repeat` (that many `a` bytes) or `multipart` (parts with
  `name`, `filename`, `headers`, `content` or `repeat`). `chunked: N` sends it in pieces of N bytes.
- A part with `"content_from_step": "<step id>"` carries the body of that earlier step's
  response, byte for byte, so a download can go back as an upload (`webui-exports` recovers
  the campaign archive it downloaded).
- A part with `"content_from_file": "<checkout path>"` carries that checkout file, byte for
  byte (`webui-package-upload` uploads the repository's Riichi archives).
- `"save": {"name": "/json/result/..."}` keeps a value from the recorded response, as an owner
  step's `save` does; the pointer is into the recorded response (`status`, `headers`, `json`).
- `${origin}` and `${authority}` are what the browser sends as Origin and Host; `${address}` is
  where the host listens. `"save_cookie": true` keeps the cookies a response sets as `${cookie}`. `"save_cookie_as": "name"` also keeps
  them as `${name}`, for a session holding two sign-ins at once.

**Frontend files.** Both hosts serve the checkout's `src-tauri/frontend`, so a frontend file's
content is not port behaviour, and recording it would make every WebUI recording stale on any
frontend change. With `"frontend_files": true` (set on every WebUI session), a `200` GET or HEAD
whose path names a frontend file (dot segments removed as the host resolves them, `/` naming
`app.html`; no encoded characters, backslashes or symbolic links) is recorded against the file
on disk, read from the checkout the tool runs from:

- a body that is the file byte for byte is recorded as `"frontend_file": "app.js"`, with
  `content-length` as `<frontend file>`; a HEAD's `content-length` likewise;
- a body that is the file with text inserted (`app.html`, where the host adds the WebUI bridge
  scripts, the mobile stylesheet and, in private HTTPS mode, the remote attribute) also records
  each insertion as `inserted`: its `line` in the file, that line's `occurrence` among identical
  lines, the `column` and the `text`. Removing the insertions must give the file back exactly,
  and `content-length` is `<frontend file + N>`. So the host's own edits, and where they go,
  are still compared exactly;
- any other body, even one byte off the file, is recorded whole as before and shows as a
  difference. A frontend file served with an `ETag` or `Last-Modified` stops the recording,
  since those would hide content.

Status and every other header are compared as before. The owner's `webui_files` vectors record
their bootstrap page the same way.

Each host must serve this checkout's frontend. The Python host serves the frontend of the
checkout its `sylvia_gm` is imported from, so with another checkout's environment (an editable
install, such as `SYLVIA_REFERENCE_PYTHON` naming another checkout's `.venv` interpreter) put
this checkout's `src` first on `PYTHONPATH`. Otherwise each frontend file that differs between
the two checkouts shows as a difference, reported as "the two hosts served different frontend
files", except an `app.html` that is this checkout's page with lines added, which shows as extra
`inserted` items.

A response is recorded as status, reason, headers (lowercased names, sorted; the hop-by-hop
`Connection` and `Keep-Alive` are left out) and body: JSON parsed, with the name of the
formatting that reproduces it as `body_encoding` (not compared, above), small text whole, anything else by size and SHA-256. The data folder and database
are dumped once the host has exited after `/api/stop`.

## Browser sessions and the scripted owner

`crates/sylvia-compare/browser` holds WebUI sessions that run against the Rust host only, with
no Python reference:

```
sylvia-compare browse --session crates/sylvia-compare/browser/<name>.session.json \
    --owner target/debug/sylvia-gm.exe [--work <folder>]
```

`browse` runs the steps, writes `browse.recording.json` in the work folder, and fails when a
`run` step exits non-zero or a step records `expect_failed`. `docs/rust-port/check.sh` runs every
browser session, and keeps the work folder of one that fails.

- `{"run": {"argv": [...], "env": {...}}}` runs a program (a `tests/*.cjs` file against the live
  host, usually with `${origin}`); its exit code is recorded and its output kept in
  `<work>/run-<id>.log`. `{"sleep_s": N}` waits.
- `"expect": {"/status": 400, "/json/error/code": "outcome_unknown"}` on an `http` step: each JSON
  pointer into the recorded response must hold that value. `"expect_same_as": "<step id>"`: the
  response's `json` must equal that earlier step's. `"save_body": "${work}/file.json"` writes the
  response body to a file, for a browser test to read.
- `{"relaunch": true}` after an `/api/stop` step waits for the host to exit and starts it again
  with the same command on the same data folder, so a browser test can check what survives a
  restart (`campaign-rules-update`). `${origin}`, `${authority}`, `${address}` and `${owner_log}`
  are refreshed and `${cookie}` is reset, so the next step usually opens `/app.html` again with
  `save_cookie`. A host that does not exit within 60 seconds records `expect_failed`.

A browser session with `"scripted_owner": {"rules": [...]}` gives the host a misbehaving owner:
the tool points the Rust host's `SYLVIA_GM_OWNER_EXECUTABLE` at itself, and runs as an owner
that answers the launch handshake, then each request by the first rule naming its method
(`crates/sylvia-compare/src/scripted_owner.rs`):

| `do` | The scripted owner |
| --- | --- |
| `answer` (default) | replies `ok` with `result` (default `{}`) |
| `refuse` | replies with `error` |
| `eof` | reads the request and ends without a reply (exit 0) |
| `exit` | ends without a reply, with exit `code` |
| `no_id` | replies `{"id": null, "ok": false}` and carries on |
| `hang` | never replies to that request |

`"times": N` limits a rule to the first N requests for its method; `"then_exit": N` and
`"then_hang": true` end, or stall, the owner after an answer (a stalled one leaves after two minutes). An unmatched `shutdown` closes
cleanly. Every request line is logged, and `{"owner_log": {"method": m, "count": n}}` checks how
many requests for `m` the owner received. Python's WebUI host always starts its own owner, so
these sessions have no recording: their `expect` values are those of Python's tests, or Sylvia's own
where the description says so. `record` and `check` refuse them. The scripted owner is part of the
comparison tool, which never ships.

## The stand-in model service

It speaks the OpenAI-compatible chat API like `cargo xtask standin`: one
model (`standin-narrator`), fixed narration, and an `update_campaign_file` tool call when
that tool is offered and the last message is not a tool result. That is enough for an opening
turn and ordinary player turns.

A marker in the latest player message (the newest user message without a `[host-seal ...]`
prefix, as `latest_player_message` in `tests/gm_context_contract.py` finds it) scripts the
reply, following `JourneyGM` in `tests/stop_resume_owner_fixture.py`:

| Marker | The stand-in | The owner sees |
| --- | --- | --- |
| `[hold]` | streams the role chunk and "Partial narration that Stop must discard.", then holds the connection until the owner closes it | a reply in progress, until Stop |
| `[fail]` | streams the same partial chunk and drops the connection mid-body, the first time it sees that player message; later requests with it are answered | a lost provider connection (`provider_error`), then a Retry that succeeds |
| `[late]` | holds before answering until a `release` step, then answers | a slow reply |
| `[fail-hold]` | fails like `[fail]` the first time it sees that player message, then holds every later request with it like `[hold]` | a lost connection, then a Retry that runs until Stop |
| `[fail-opening]` | looked for anywhere in the request's messages, once: fails like `[fail]`. Put in a campaign's name, it reaches the opening | an opening that fails, then a Retry that succeeds |
| `[hold-opening]` | looked for the same way, once: holds like `[hold]` | an opening in progress, until Stop |
| `[call-anyway]` | looked for anywhere in the request's messages: where the latest callable-tools record says no tool can be called, calls the Campaign File tool anyway, until a tool result answers it | a model that ignores `tool_choice: none` (differences D44) |
| `[call-always]` | as `[call-anyway]`, but a tool result never stops it: it calls the Campaign File tool at every step where none can be called | a model that keeps calling a tool where none can be called, so a narration Retry fails (#841) |
| `[call:<suffix> <json>]` | calls the first offered tool (in request order) named `<suffix>` or ending `_<suffix>`, with `<json>` as its arguments byte for byte | a GM tool call, such as a rules check or an attack |
| `[call-text:<suffix> <json string>]` | the same, but the arguments are the string's content, which need not be JSON: `[call-text:roll "{\"dice\": tru"]` sends `{"dice": tru` | tool-call arguments the owner must refuse as not JSON |

`[call:...]` scripts a mechanics turn. The suffix is ASCII letters, digits and underscores; one
space and one JSON value follow, then `]`, and anything else is left as plain text. A message
may carry several markers: they are called in order, one a round, each after the previous
one's result. Once the last marker's result is the last message, or the next marker's tool is
not offered, the stand-in answers as it would without markers: the Campaign File update, then
the narration. A marker call's id is `standin-mechanic-<n>`, where `<n>` is one more than the
number of assistant tool-call messages in the request, so every platform records the same id;
the Campaign File call keeps `standin-call-1`. `journey` narration echoes the message without
its markers, as it does `[hold]`, `[fail]` and `[late]`. A message without `[call:...]` gets
the same replies as before the marker existed.

It is a small HTTP/1.1 server on `std::net`, because holding a stream open and dropping one
mid-body need control of the socket.

## Sessions so far

| Session | Covers | Python owner |
| --- | --- | --- |
| `startup` | First start on an empty folder, bundled package install, opening reads, an unknown method, error replies | recorded on Windows and Linux; reproduces on a second run |
| `ruleless-turn` | Connect a model, No Ruleset campaign through the interview, GM opening, one player turn, reads | recorded on Windows and Linux; reproduces on a second run |
| `tool-arguments-invalid` | `ruleless-turn`, but in the player turn the GM calls `search_campaign_knowledge` three times with arguments that are not JSON (`[call-text:...]`: a string left open, a bad literal on line 2, a trailing comma). Each is refused with `provider_tool_arguments_invalid_json`, and the next model request carries its `json_error` (reason, line, column, position) as the model is shown it. This pins the JSON locator's wording end to end (#624). The third refusal is the turn's third mistake, so the turn stops for the player (`provider_turn_needs_player`) and its narration interruption identity is an alias | none: recorded from the Rust owner at `876ca50b`, before the JSON reader changed, and reviewed by hand; re-recorded at `4f662ac5` for the one count of mistakes (differences row 85); recorded on Windows and Linux; reproduces on a second run |
| `gm-prose-instead-of-call` | `ruleless-turn`, but the stand-in answers the player turn with prose only (`[prose-only]`), never the Campaign File call the turn requires: the qwen3:14b case. Sylvia corrects it twice, then the third mistake in a row stops the turn with a question for the player (`provider_turn_needs_player`) instead of an error | none: recorded from the Rust owner at `4f662ac5`; recorded on Windows and Linux; reproduces on a second run |
| `gm-rules-refused-attack` | `fc-combat-attack`, but Dera Flint stands 70 ft away and the player throws a spear (range 20/60 ft) at her. The Ruleset refuses the attack as beyond the weapon's long range; the refusal releases the pending intent, and the GM updates the Campaign File to narrate it and settle the turn (#822) | none: recorded from the Rust owner at `4f662ac5`; recorded on Windows and Linux; reproduces on a second run |
| `stop-redirect` | Stop a held reply, the Retry offer and history, a redirecting message, a `[late]` reply read while running and then released | recorded on Windows and Linux; reproduces on a second run |
| `stream-leases` | The supervisor's stream leases on a stand-in GM campaign: the narration and provider stream commands' argument refusals and their answers with no lease (a heartbeat with no claimed generation is pending, #785); a held GM reply whose tracked lease is heartbeated (claimed, generation required, stale, renewed), disconnected (stale, then the grace deadline), refused a heartbeat while disconnected, reconnected (stale, then the replay and generation 2) and renewed; Stop interrupts the attempt and drops the lease, so a heartbeat and a reconnect are told it ended (#785) and the other stream commands are refused. `attachment_deadline` and `disconnect_deadline` are monotonic and ignored (presence compared) | recorded on Windows and Linux; five reproductions on each |
| `slow-own-call` | A held GM reply while a command of the application's own takes 20 s (`hold_saves_s`, then create_builder_chat): the page beats during it, each beat is answered at once and the reply is told to its end; the page leaves for 10 s of it, comes back during it, and the reply is told to its end; a reply that ends while its page is away is completed, and the page is told so when it is back; Stop during it is answered when the save is done, and the reply ends as stopped (#1301) | none: Python refused the beats and lost the reply; recorded from the Rust owner |
| `library-commands` | Owner commands on campaign-snapshots' two campaigns and a third draft: navigate_guided_campaign_draft (argument refusals; an unknown step, a stale revision, an unknown campaign, another campaign's Interview, an invalid identity; a navigation back, its replay and a second one), player_projection, model_guidance (removed by #561, so each call is refused as an unsupported method), archive and restore of a standalone Builder chat twice each (refused for a campaign's Interview and an unknown session), delete_reusable_library_entry (arguments, an unsupported kind, each kind's identity, version and confirmation fences), guided_campaign_contribution (refusals; each step), save_reusable_campaign_plan (refusals; no draft has a Derived Plan) and inspect_provider_thinking (refusals; no thinking) | recorded on Windows and Linux; five reproductions on each |
| `creation-subflows` | The Campaign Interview's branches on a new draft beside campaign-snapshots' campaigns: start_guided_creation_subflow's Character File copy and general profile checks, its launch arguments read after the references and the child's model (an unknown parent, an unconfigured model), a stale revision, an unknown purpose, a Setting Builder chat launched with its references, its replay and a second launch; return_guided_creation_subflow's refusals and an independent chat's return refused; then at the specific requests a customization subflow, its replay, an adaptive interpretation without a trigger, its return and replay; save_reusable_campaign_plan still refused | recorded on Windows and Linux; five reproductions on each |
| `character-chat` | Character chat through the owner: the action's refusals and an empty catalog; create with no default model; after a provider and an imported card, create's refusals (an unconfigured model, a stale card version, an unknown card, a missing identity, a blank user name), the chat and its replay; open's refusals; send's refusals (an unknown chat, a missing identity, text not a string or blank, the count not an integer, a bool, stale), a reply on the stand-in and its replay, and a send while a held reply is busy. `created_at` and `updated_at` are the real clock and ignored | recorded on Windows and Linux; five reproductions on each |
| `sequences-panels` | The player's action queue and panel actions on an SRD Lite campaign after one d20_test check, its GM session opened: action_sequence's refusals and none saved; compose_action_sequence's arguments in Python's order and the queue's checks, an empty queue read back; execute_action_sequence without and with its confirmation; execute_panel_action's arguments, selections that are not an object or not the panel's form, an unknown surface, action, revision and session, a preview, then the SRD inventory action refused by its own precondition (no panel action commits in this session) | recorded on Windows and Linux; five reproductions on each |
| `campaign-sequels` | Appending an authored adventure to a Severed Lands campaign started from the bundled A Debt in Iron (stand-in model): the three sequel commands' arguments in Python's order and their refusals before an ending; one GM turn resolving both acts, their objectives and the open-world ending; then an unknown source, a different snapshot, a different fixed Player Character, a required companion, the bundled Plan's repeated private fact, a preview, the append's stale and review checks, the append, its replay and a conflicting replay. The three saved sources are made by Python's own library (`crates/sylvia-compare/fixtures/campaign-sequels/generate.py`) | recorded on Windows and Linux; five reproductions on each |
| `panel-receipts` | Panel action receipts and control availability on an SRD Lite campaign after one d20_test check, its GM session opened: panel_action_receipt's arguments in Python's order and none before a commit; player_action_availability's arguments, the request list's shape, a stale revision and another campaign, then six controls; prepare-melee committed and its receipt read back, the identity conflict (another selection, control, revision or no session), its replay at the old revision and the conflict at the new one; activate-melee's receipt before and after its commit, the first still recovered; the controls after each commit | recorded on Windows and Linux; five reproductions on each |
| `builder-sources` | Attaching local files to a standalone Builder chat: ingest_builder_sources' argument refusals in Python's order (the session, an unsafe ingestion id, source_paths not a list, empty, nine, a number, an empty path), an unknown session, a missing file, a folder, an unsupported file and a batch with one; two text sources, the same batch again, a second batch, and the session history with their evidence | recorded on Windows and Linux; five reproductions on each |
| `fail-retry` | A reply lost mid-stream, the Retry offer, plain and redirecting input refused, Manual Retry and its replay | recorded on Windows and Linux; reproduces on a second run |
| `reopen` | Stop and a failed reply, each followed by a restart on the same data folder; the offer survives, a redirect and a Manual Retry answer | recorded on Windows and Linux; reproduces on a second run |
| `webui-guard` | The local WebUI host's boundary, request by request: cookie, Host, Origin, Sec-Fetch, the same-origin header, command checks and idempotency, renamed arguments, asset path tricks, downloads, upload names and size limits, unknown routes, Stop | recorded on Windows and Linux; five reproductions on each |
| `webui-remote` | Private HTTPS mode: the sign-in page, the remote Host only, access-key sign-in, the remote cookie, sign-out, the sign-in budget, Stop | recorded on Windows and Linux; five reproductions on each |
| `webui-exports` | The campaign export and recovery through the WebUI host: a campaign made through the interview (stand-in model), exported and downloaded (byte-identical between the hosts), the refused export identities and an unknown campaign, an export under the same identity again, the download uploaded back as a recovery (refused while the campaign exists, recovered after trash and purge, refused under the wrong suffix), an unknown download, Stop. `etag` and `last-modified` follow the download file's modification time and are not compared | recorded on Windows and Linux; five reproductions on each |
| `admin-commands` | Owner commands with no turn behind them, on a No Ruleset campaign made through the interview: the catalog before and after the campaign exists, database backups and their refused identities, the provider setup page's refusals (a shipped preset would open a browser, so none is opened), and Full Audit: status, the record and flag refusals, switching it on and off, and exports (refused destinations, a fresh file, the same file again, one while it is off). The backup and both export files are compared | recorded on Windows and Linux; five reproductions on each |
| `admin-srd` | The same commands on an SRD Lite campaign made from the bundled A Debt in Iron plan, before its GM opening: the catalog with the Ruleset's 148 tools (before and after Full Audit is used), a backup of a database holding a mechanics campaign, and Full Audit switched on, read, exported and switched off. Nothing is captured: traces come from GM turns, which wait for the Rust turn loop | recorded on Windows and Linux; five reproductions on each |
| `package-install` | Installing packages through the owner on a fresh profile: `install_package`'s refusals (missing archive, not base64, non-ASCII, an archive that is not a package, a missing install id), the Riichi 0.1.0 archive inline and again under the same install id; `install_package_file`'s refusals (missing path, a missing file, a folder, a missing install id) and the Riichi quick-test setting package from a file. A failed file install is left out (Python's import-repair offer is `rust_port_pending`) | recorded on Windows and Linux; five reproductions on each |
| `webui-package-upload` | Package uploads through the WebUI host: no file selected, the Riichi 0.1.0 archive and the quick-test setting package installed from uploads, an upload without an install id, Stop. A failed install is left out, as in `package-install` | recorded on Windows and Linux; five reproductions on each |
| `builder-chat-edit` | Renaming and deleting Builder chats before any exists: missing parameters, display names, identities, the exact deletion confirmation, an unknown chat | recorded on Windows and Linux; five reproductions on each |
| `builder-chat-create` | Standalone Builder chats created through the owner: the refusals before a default model exists, the stand-in model made the default, a chat from it and its replay (a changed display name is an idempotency conflict), chats with an explicit model and start settings (an accepted speed, a refused effort and speed, a model the catalog does not list), refused display names, the index, a rename, an inexact and an exact delete, a deleted chat's operation run again, and `resume_agent_session`'s refusals | recorded on Windows and Linux; five reproductions on each |
| `session-switches` | A Builder chat's reasoning and speed switches and steering with no live run (the stand-in model advertises no efforts or speeds): the reasoning refusals in Python's order, the special values accepted for the chat and cleared, the next-reply scope refused (#605), the speed refusals with `standard` and `null` saved, and steering's refusals, including the loop's own with no live run | recorded on Windows and Linux; five reproductions on each |
| `session-reads` | Session reads and the narration stream commands before any turn runs, on a No Ruleset campaign's DM session and a Builder chat: session_context and session_history_page (a limit, a cursor, every refused limit and cursor, unknown sessions, the reasoning and speed state after a refused next-reply effort (#605) and a saved speed), and each stream command's refusals with no live attempt (a heartbeat with no claimed generation is pending instead, #785) | recorded on Windows and Linux; five reproductions on each |
| `submit-refusals` | submit_session_input before any turn runs, on a No Ruleset campaign's DM session and a Builder chat: the owner's reservation refusing a missing session, every check of the handler in Python's order, question answers combined or misplaced, the /model command (picker, refused forms including `--once` (#605), by name and id, Settings too), the role and turn checks, the GM branch up to the run, a player action's response basis (an unknown action, also automatic, and on the chat), and switch_session_model's refusals and modes (`once` refused, #605). A submit that runs a turn or compaction waits for lane 4's loop (T5a) | recorded on Windows and Linux; five reproductions on each |
| `turn-refusals` | The turn commands' refusals before the session loop runs, on a No Ruleset campaign's DM session and a Builder chat: start_dm_session's missing identities and every mismatch (another campaign, a Builder chat, another TURN, an unknown session); manual_retry_session up to the retry; stop_agent_session's missing and unknown session. Starting, retrying and stopping for real wait for lane 4's loop (T5) | recorded on Windows and Linux; five reproductions on each |
| `package-reads` | Reading installed package candidates on a fresh profile: package_candidates with the bundled Riichi and SRD Lite candidates and again after Riichi 0.1.0 is installed; inspect_package_candidate's refusals and both Riichi candidates; package_candidate_text's missing fields, the export-only check before the candidate is read, an unknown candidate and package, prompts, JSON, notices, a missing file, an unsafe path and a runtime over the text limit; compare_package_candidates' refusals and four comparisons | recorded on Windows and Linux; five reproductions on each |
| `campaign-snapshots` | snapshot and display_snapshot on an SRD Lite campaign with a party and a Riichi Mahjong campaign whose package declares engine-private state (its state is still empty before a match starts), and each command's missing and unknown campaign | recorded on Windows and Linux; five reproductions on each |
| `action-commands` | The direct action and TURN commands on an SRD Lite campaign with no turn run: execute_action's argument refusals in Python's order and its authority refusals, a d20_test check, its replay and both idempotency conflicts; resolve_mechanics_choice with no pending choice; retryable_interruption with no interruption; open_turn and complete_turn, including acting in a second TURN; begin_campaign_construction's refusals | recorded on Windows and Linux; five reproductions on each |
| `player-action-refusals` | A player's direct action on an SRD Lite campaign after one d20_test check: execute_player_action and preview_player_action refuse non-object sources and selections, every field in Python's order, an unknown campaign or session, a stale revision, and each source form malformed, out of range or naming nothing saved; a mechanics-choice source on a carded action is Python's `KeyError` (internal_error). Shipped result cards carry no player controls | recorded on Windows and Linux; five reproductions on each |
| `campaign-construction` | confirm_new_campaign (refusals in Python's order, a confirmation with no packages, its replay and conflict, one with SRD Lite's candidate), begin_campaign_construction's success, replay and conflict, and complete_campaign_construction (refusals, completion, replay, conflict, unknown campaign). Python's confirmation makes uuid4 campaign identities: campaign and lock identities are aliases, and six hash cells over payloads holding them are ignored by exact pointer; those columns are proven byte for byte with fixed identities in `campaign-snapshots` and `action-commands` | recorded on Windows and Linux; five reproductions on each |
| `plan-export` | export_campaign_plan_file on a fresh profile: its argument refusals in Python's order, a stale digest and an unknown Plan refused before anything is written, three built-in Plans (Last Cart Through, A Debt in Iron, the Riichi Quick Test) exported through a disposable library, and one export repeated; the bundles are compared by SHA-256 | recorded on Windows and Linux; five reproductions on each |
| `campaign-panels` | campaign_panels on an SRD Lite campaign with a party and a Riichi Mahjong campaign with its table panel: the refusals in Python's order (a missing or empty campaign id; after_revision a bool, a float, text or negative, refused before the owner; an unknown campaign), each campaign's panels with no revision, null and 0, and the owner's refusal of a revision past the current one | recorded on Windows and Linux; five reproductions on each |
| `rules-update` | The campaign rules update on the two campaigns of campaign-snapshots: each command's argument refusals in Python's order; options on an unknown campaign, SRD Lite (none) and Riichi (the bundled snapshot offered), and again after an installed Riichi 0.1.0; previews of unknown ids and both candidates with the DM session open and after it stops; adoptions refused for a confirmation that is not a preview hash, the reviewed conflicts, a stale revision and lock, an unknown candidate and campaign. No shipped fixture gives a compatible update, so the committed adoption is covered by lane 3's `rules_update` vectors. A preview across different package sets is left out: Python lists added packages in set order, which follows the hash seed | recorded on Windows and Linux; five reproductions on each |
| `desktop-update` | The desktop updater as 0.4.1 ships it (no trusted key): the unavailable state, every refusal, the request and host checks, the reservation, abort and shutdown rules, both update gates, and the startup check with seeded receipts and launch fields | recorded on Windows and Linux; five reproductions on each |
| `desktop-update-recovery` | The recovery-only owner: an update interrupted mid-apply met by the desktop's update context, its bounded recovery pipe, the refused methods and shutdown, and launches without a reply or with the ordinary refusal | recorded on Windows and Linux; five reproductions on each |
| `ready-campaigns` | The prepared campaigns: the catalog; each of the four started as a local copy, one start replayed; a changed and an unknown template refused as not created, and the same start again stopped by its fence; a start without the model guidance override, which starts at once since #561, then the same start replayed with it; editable copies of a prepared party and a changed customization refused; a start without its name; the index and a snapshot. The Plan copies in each campaign folder are compared | recorded on Windows and Linux; reproduces on a second run |
| `card-import` | Desktop character card import on a fresh profile: preview_character_card_file's refusals (no path, an empty path, a .txt file, a folder, an unsupported card), a V2 JSON card previewed twice and a V3 PNG card; confirm_character_card_import's refusals (no digest, a malformed digest, an unknown preview) and both cards confirmed, one twice. The previews, retained originals and saved profiles are compared. A missing file is left out: its `OSError` text differs per platform | recorded on Windows and Linux; reproduces on a second run |
| `imported-lore` | A No Ruleset campaign started with an imported lorebook: the file previewed and saved, a Start naming one that isn't there refused, the opening, two turns that match no entry, a turn that matches one and has the Game Master rewrite it, and a turn after a restart. Its requests show where imported lore sits and that nothing is sent twice | recorded on Windows and Linux |
| `import-repair` | Builder import repair on a fresh profile: a package and a Plan that fail to install, each offered as a repair; start_import_repair's refusals (no default model, a missing, malformed and unknown repair, no operation), a package repair chat started (its draft staged), started again (a replay) and under another operation, the default model chosen, and a Plan repair chat (its snapshot unfolded into the draft); the chat index. The staged drafts are compared | recorded on Windows and Linux; reproduces on a second run |
| `srd-mechanics-turn` | An SRD Lite campaign from the bundled A Debt in Iron plan with its fixed character, the GM opening, and one player turn in which the GM makes a skill check (`[call:d20_test ...]`, not spatial) and then updates the Campaign File; reads | recorded on Windows and Linux; five reproductions on each |
| `fc-campaign-progress-finish`, `fc-campaign-progress-continue` | `test_fc_campaign_progress` (generated by `fixtures/fc-journeys/generate.py`): The Long Way Round started through the Interview with a level-2 Fighter published in the Character Builder (`[call:publish_participant_artifact ...]`), Ready and Begin; both acts played with the test's own reads and Campaign File writes as markers, the ending refused before the escort, the act markers, the open-world ending, then the player's `finish` or `continue` choice (an ending choice admits no other input, so the stand-in's narration after it is refused and the choice is kept) | recorded on Windows and Linux; two reproductions on each |
| `fc-campaign-journey` | `test_fc_campaign_journey` up to the opponent's admission: The Sparring Debt started as above, then the GM prepares Dera Flint from her authored statistics through its own tool and settles the Campaign File. The encounter start is left out: initiative is seeded from random action identities, so two Python runs differ in order, phase and row order | recorded on Windows and Linux; two reproductions on each |
| `fc-party-combat` | `test_fc_party_combat` up to the group encounter: The Long Way Round started with a Player Character and a companion, each built in the Character Builder, then the GM prepares the veteran training guard with its Multiattack and settles the Campaign File (the fight is left out for the same reason) | recorded on Windows and Linux; two reproductions on each |
| `srd-lite-inspection` | `test_package_inspector_runtime`: the bundled SRD Lite candidate's complete inspection on a fresh profile | recorded on Windows and Linux; two reproductions on each |
| `provider-settings` | Provider connections on an empty folder: saving a custom service (identity, headers, sealed key) and a local runtime, the refusals for a mismatched transport, a bad header and an unknown preset, the default model, new-chat defaults with their effort and speed checks, removal, and the resolver reloading after each change | recorded on Windows and Linux; reproduces on a second run |
| `account-connections` | The Claude Code connection on an empty folder, offline: its status before Sylvia's copy is installed, the refused actions and options, sign-in, model registration and sign-out refused until the copy exists, and cancel; then the ChatGPT connection's refused actions (unknown, a number, none), refused before any Codex runtime is looked for | recorded on Windows and Linux; reproduces on a second run |
| `compact` | `/compact` on a No Ruleset campaign's DM session after its opening and one player turn: the working-context checkpoint written from the saved history, and the request and terminal evidence around it | recorded on Windows and Linux; reproduces on a second run |
| `opening-retry` | A GM opening that fails (the campaign's name carries the stand-in's `[fail-opening]` marker), the Retry offer and history, then a Manual Retry of the opening, its replay and the read-backs | recorded on Windows and Linux; reproduces on a second run |
| `opening-retry-call-anyway` | `opening-retry` with a model that calls a tool where none can be called (the stand-in's `[call-anyway]` marker): the narration Retry answers the call with a tool error, counted as one mistake, and the model narrates next (differences D44) | recorded on Windows and Linux; reproduces on a second run |
| `opening-retry-fails` | `opening-retry` with a model that always calls a tool where none can be called (the stand-in's `[call-always]` marker): the narration Retry's third call asks the player, then the same Retry identity is repeated twice and answers the same each time, keeping the first terminal (differences D45) | recorded on Windows and Linux; reproduces on a second run |
| `action-queue` | The SRD Lite campaign from the bundled A Debt in Iron plan opened by the GM, then one player turn in which the GM, through the stand-in's call markers, reads the action-queue controls (the campaign's panels), reads the queue (none yet), composes an empty queue, executes it with its confirmation, reads it back and executes it again without one: the agent's three queue operations inside the turn's own campaign work | recorded on Windows and Linux; reproduces on a second run |
| `ledger-fixed-turn` | `ruleless-turn` with the fixed tool list (`env`: `SYLVIA_GM_TOOL_LIST=fixed`): the GM's opening and one player turn planned, journaled and sent by the context ledger, its journal records saved as session evidence. Its journal identities are the built-in aliases and its chain is checked by the recording's `journal_chain` (see the defaults above) | recorded on Windows and Linux; reproduces on a second run |
| `ledger-fixed-reopen` | `reopen` in context-ledger mode with the fixed tool list (the same `env`): a held reply and a failed reply stopped, the owner restarted after each, so the context ledger rebuilds the journal from its saved records before the redirect and the Manual Retry are planned. Its journal is compared as `ledger-fixed-turn`'s is, the rebuilt chain checked by `journal_chain` | recorded on Windows and Linux; reproduces on a second run |
| `ledger-loader-turn` | `srd-mechanics-turn` on the production tool list, which on the stand-in's route is Sylvia's tool loader: the GM calls the skill check before reading it (refused with its definition), calls a mechanic that is not offered and one with no readable envelope (each refused), reads the check's arguments (`read_tool_arguments`) and calls it through `call_mechanic`; the ledger journals the definitions, callable and choices records. `srd-mechanics-turn`'s dice rules, `ledger-fixed-turn`'s inference alias, and exact pointers for the one journaled record that hashes the roll and the roll-carrying request's `Content-Length` | recorded on Windows and Linux; reproduces on a second run |

`srd-mechanics-turn` declares more rules than the others, because a mechanic is random on
every Python run:
- **Ids:** its `action_id` (`action-<hex>`) and its provider idempotency key
  (`provider-<hex>`) are fresh `uuid4` values, so they are aliases.
- **Hashes:** the `payload_hash` of the `actions` and `idempotency_records` rows hashes them,
  so it is ignored.
- **Dice:** the tool's dice seed hashes the `action_id`, so the roll differs every run. The
  session's check has target number 1, so the outcome does not. Only the roll's own values are
  ignored: `_d20_test`/`d20_test` `results` and `total`, the adjusted total, the result card's
  `equation` roll and total and its `details` value. The `scrub` rules replace the same values
  inside the JSON text of tool results and narration facts. The roll's digits also change the
  size of the request that carries them, so that one request's `Content-Length` value is an
  `ignore_pointers` entry; its body is still compared. Everything else about the check must
  match: the outcome, the modifiers, the card and the resulting state.

`ready-campaigns` creates campaigns through `confirm_new_campaign`, whose campaign identity is
a fresh `uuid4` on every run:
- **Ids:** the campaign identity, and the identities derived from its digest (the Game Master
  session, TURN, attempt, handoff, construction, evidence and Plan identities, the lock
  identities and the initial continuity entries), are aliases. A TURN identity is also an object
  key in a snapshot's `turns`, so that one pattern is also an alias without keys.
- **Hashes:** the stored payload, content and canonical-representation digests in database rows
  hash those identities, so they are ignored. Their formulas are proven by lane 3's
  `campaign_creation` and `construction_handoff` vectors instead.
- **Timing:** the start's `timing_ms` values (`resolve_party`, `local_start`) are ignored.

`import-repair`'s repair identity hashes the selected file's path in the work folder, which differs every run:
- **Ids:** the repair identity, the source message and the chats derived from it are aliases.
- **Hashes:** the three Builder chats' stored `payload_sha256` hash those identities, so those three pointers are ignored.
- **Receipts:** `import-repair-sources/` holds the private receipts, which name the machine path, so their content is volatile, and a `scrub` rule replaces their `source_path` before a recording is written.

`stop-redirect`, `fail-retry` and `reopen` follow the Stop, Retry and reopen contract fixtures in
`tests/stop_resume/contract.cjs`, with the session's snake_case parameters where the desktop
sends camelCase ones.

Wanted next, each by the lane that ports the behaviour: an SRD Lite check and an attack
(lane 2); a Builder draft edited and published (lanes 1 and 4); archive, restore, export and
recover (lane 3); a chat's model switch (lane 4).
