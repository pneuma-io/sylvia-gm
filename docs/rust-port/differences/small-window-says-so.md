# A model whose context window is too small says so, in sizes

- Part: Playing
- Why: on a model with a small context window a campaign was made and its opening never came, or a
  reply stopped partway. The message named "the latest exchange" and "a bounded source read", and no
  sizes (#1397).
- Test: `crates/sylvia-owner/tests/opening_size.rs`, `tests/frontend_small_window.browser.cjs`, and
  the sentences' own tests in `crates/sylvia-provider/src/small_window.rs`.

Before a new campaign's opening is sent, Sylvia measures the real request for its Ruleset, party and
model. When the model's declared window is smaller, a card in the story names both sizes and offers
"Choose another model", "Start anyway" and "Check again". The campaign is already saved and nothing is sent until
the player chooses. A window nobody declared, or one that is large enough, shows no card and the
opening is sent as before.

While the card waits, Sylvia measures again only when the answer can have changed: another model,
the model's settings or the campaign's saved state changed, the campaign is opened, or the player
presses "Check again". For a model on the player's own computer that asks its server which models it
has and how large a window it loaded, for at most five seconds and with nothing else waiting; no
text of the campaign goes out. When that server is silent, or answers without a size, the card stays
and says so, and the opening never starts by itself. A model on the player's own computer or network
that was added as a custom connection, with no limit set, keeps the card too; it has no "Check
again", because Sylvia has nothing to ask such a server, and a limit set in Settings is measured at
once. A model anywhere else that has no window to compare, such as one that runs through Claude Code
or Codex, starts the opening once the player chooses it. In the Trash the card is hidden and nothing
is measured or started; Restore brings it back, and permanent deletion removes the waiting start.

A model that LM Studio, or another local server, loads again with a different window is used with that
window from the next reply on. Before, Sylvia kept the window it first read until it was restarted.

When the model's server refuses a request that cannot be shortened, the player reads the window's
size and what to do: load the model with a larger window or choose another, then press Retry (in a
Builder chat, send the message again). `/compact` on a chat with nothing to shorten says that. When
nobody has set the model's limit, a refused opening also says where to set it.

The code is `opening_size` in `crates/sylvia-agent/src/provider_session/opening_size.rs`,
`small_window` in `sylvia-provider`, and `cannot_shorten` in `working_context.rs`.
