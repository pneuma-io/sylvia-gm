# The Combat Lab

One prebuilt fight on a web page, with nothing to install and no model. For the same choices the
page shows what the desktop app's combat map shows, because it is the desktop app's own code: the
play page's files, and the engine, store and player commands compiled to WebAssembly.

## What runs where

| Part | Where it comes from |
| --- | --- |
| The page | `src-tauri/frontend/app.html` and what it loads, with `lab/page`'s bar, loading line and endings put in when the page is built. |
| The transport | `lab/page/lab.js` takes the place of the desktop host: it gives `host-commands.js` its `invoke`, and removes every bridge method the Lab doesn't answer, which the page already copes with. |
| The engine | `crates/sylvia-lab`, compiled for `wasm32-wasip1`, in a web worker (`lab/page/worker.js`) so the page never waits on it. |
| The player's commands | `crates/sylvia-commands`, the same handlers the desktop's owner process uses. |
| The enemy's turns | The fight's own rules (below), where the desktop has its Game Master. |

The worker and the engine exchange files in an in-memory folder: a request, a reply, the saved
fight. The saved fight is an ordinary campaign database. Nothing the visitor does leaves the page.

A control that needs a Game Master's decision is off, with one reason the Lab gives.

## A visitor it can't be played for

`lab/page/can-run.js` loads first, in a script old browsers can read. It looks for what the page
needs (a pointer other than a finger, a window as wide as the desktop app's smallest, WebAssembly and
the newest browser features the app's page uses) before anything is downloaded. When something is
missing, or the engine can't get its memory, the download fails or the setting up takes longer than
45 seconds, the page says which in plain words, with the fight's picture, what does play it and the
download link. `tests/lab_visit.cjs` is one visitor for each.

## A fight is data

A fight is a folder with a `fight.json` (`lab/fights/wolves`): the characters, the starting state, the
calls that set it up, the enemy's rules, the endings and a picture of it. `crates/sylvia-lab/src/fight.rs` is the
format. The Lab's code names no Ruleset, creature, spell or tool, so another fight, or another
Ruleset's, needs no code.

The fight's `names` say where in the Ruleset's state its rules read. A field the rules don't keep would
read as empty, and the enemies would stand still with no error. So a fight isn't made when it reads a
field its Ruleset's `state_kinds` don't declare, or compares one with a value it can never have.

`turns` is an ordered list of rules. When the page asks for the response to a saved player action,
the Lab takes the first rule whose `when` holds and whose call the Ruleset accepts, saves it as the
Game Master's action, reads the state again, and goes on until no rule applies. A rule `each` of the
`cast` is for is tried for every one of them, the `nearest` first, so one rule plays any number of
enemies against any number of heroes. The calls go through
the same admission as a Game Master's, so a rule can't do what the Ruleset refuses. The response is
saved the way the desktop saves one, and the worker pauses between calls so each is seen.

The Ruleset marks some tools as the engine's own, like opening the next creature's turn, and the app
takes those by itself before it asks its Game Master anything. The Lab takes the same ones, from the
app's own list, so a fight's rules say only what the enemy decides. A Game Master always closes its
reply with words, so a fight has some of its own, its `closings`. A fight that reaches one of its
`endings` stops there, with the map as it was.

## Building it

```
cargo xtask lab --output DIR [--fight DIR] [--package ARCHIVE] [--downloads DIR]
```

This makes the saved fight from its folder and its Ruleset package and from nothing else, compiles
the engine, and writes a folder any web server can serve. `--package` takes an archive from outside
the repository. The Ruleset's rules are read here and saved beside the fight (`rules.bin`), so the
page doesn't parse them.

SQLite and zlib are C, so the build needs a C compiler for the browser. `xtask/src/lab.rs` pins one
by address and hash and keeps it in the target folder; nothing else in the repository uses it.

The page's address needs `'wasm-unsafe-eval'` in its `script-src`, to compile the engine, and
`style-src-attr 'unsafe-inline'`, because the map sets its positions in `style` attributes. Style
blocks in the page stay refused. `tests/lab_server.cjs` has the whole policy, and the tests use it.

## What keeps it the same

- `cargo xtask browser-check`, in `lint`: the crates the page runs compile for it. No C compiler.
- `crates/sylvia-lab/tests/fights.rs`, in `tests-sylvia-lab`, which every change to a Ruleset's data runs:
  each fight is made on the rules as they are, and each of its enemies does something in each of two
  rounds. No browser and no C compiler.
- `check.sh --part lab`: builds the page, plays whole fights on it in a browser using only the
  controls it offers (`tests/lab_play.cjs`), which must reach a win and a loss with nothing refused
  but for the causes the try-everything record already holds.
  `tests/lab_visit.cjs` then checks what the page says to a visitor it can't be played for.
  `tests/lab_page.cjs` opens the same saved moments in the page and in the app itself, and compares
  the map, the panels and the story element by element.
  `crates/sylvia-lab/tests/sameness.rs` then gives every call the page made to the desktop owner's own
  dispatch, on the same saved fight with the same dice, and compares the replies whole. There the
  enemy's turns run through the app's real session loop, on a model that makes the fight's calls.
