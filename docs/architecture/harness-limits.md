# Harness limits

Sylvia is an agent harness with a game engine. In the provider, agent loop, owner and page, it
sends, recovers and retries. It refuses only for a real game rule, which the engine owns, and it
asks the player when the model is stuck (architecture contract §9.4).

This register lists every limit the harness declares: sizes, counts, retries and timeouts.
`cargo xtask ratchet` fails when a limit constant in `sylvia-provider`, `sylvia-agent`,
`sylvia-owner` or the page scripts is missing here.

**A new limit that can stop or refuse a player** goes in the first table, with a leading harness
(Claude Code, Codex, OpenCode or Cline) that does the same and a source link. If none does, the
limit is not added: Sylvia sends, recovers or asks instead. **A resource or safety bound** goes in
the second table, with its reason.

Sources cited below (read from source or docs):
- **Claude Code:** [environment variables](https://code.claude.com/docs/en/env-vars) and [interactive mode](https://code.claude.com/docs/en/interactive-mode#queue-messages-while-claude-works).
- **Codex:** [`model-provider-info/src/lib.rs`](https://github.com/openai/codex/blob/cf3c50ff40c12d479c23adcc8b6210b70cd5f036/codex-rs/model-provider-info/src/lib.rs) and [`protocol/src/user_input.rs`](https://github.com/openai/codex/blob/cf3c50ff40c12d479c23adcc8b6210b70cd5f036/codex-rs/protocol/src/user_input.rs).
- **OpenCode:** [`core/src/model-retry.ts`](https://github.com/anomalyco/opencode/blob/da234d3560a7cac731e2a0609d38e0b8dc69910e/packages/core/src/model-retry.ts) and the [`doom_loop` permission](https://github.com/anomalyco/opencode/blob/da234d3560a7cac731e2a0609d38e0b8dc69910e/services/site/src/docs/v1/content/permissions.mdx).
- **Cline:** [`mistake-tracker.ts`](https://github.com/cline/cline/blob/1abc0b82a45a9fe76e72573aaa323e6167a8fbfa/sdk/packages/core/src/runtime/safety/mistake-tracker.ts) and [`mistakes.ts`](https://github.com/cline/cline/blob/1abc0b82a45a9fe76e72573aaa323e6167a8fbfa/apps/cli/src/runtime/interactive/mistakes.ts).
- **Anthropic web search tool:** [`max_uses`](https://platform.claude.com/docs/en/agents-and-tools/tool-use/web-search-tool).

"Changes in" names the #789/#744 pull request that brings a limit into line. Until then the row
records today's value.

## Limits that can stop or refuse a player

| Limit | Where | Value | Leading harness | Changes in |
| --- | --- | --- | --- | --- |
| `GM_MODE_MINIMUM_CONTEXT_TOKENS` | removed from `sylvia-provider` `context_fit.rs` | none (was 131,000 tokens for a local GM model) | None refuses on a window floor (OpenCode and Codex compact from measured usage) | removed (#758) |
| Retry policy (`RetryConfig`, `MAX_TIMEOUT_RETRIES`, `UNREACHABLE_WINDOW_SECONDS`, `UNREACHABLE_GAP_SECONDS`) | `sylvia-provider` `types.rs`, `retry.rs` | One policy for every provider: 10 retries, 2 s doubling to 10 s (or the server's `retry-after`, for an hour of such waits at most: a server that asks for more ends the request at once, and the player reads how long it asked for); 3 of them at most for timeouts; a busy or overloaded service (HTTP 502, 503 or 529, or an error that says so inside a reply) waited for as a rate limit is, for every provider; an unreachable network or unresolved name retried for an hour at up to 30 s apart, outside the 10. A GM, Builder or character chat stream is retried the same way while it fails before its first chunk (the connection and headers), and so is a ChatGPT sign-in request whose fresh Codex runtime fails before its first chunk (start, `account/read`, `thread/start`, history, `turn/start`, or a turn that lost its connection; whether the network is unreachable is judged by one `HEAD https://chatgpt.com/` after such a failure, #1030), and so is a Claude sign-in step that Claude Code ends with a connection failure, a timeout or a busy service before its first chunk (#1031). Claude Code's own retries come first, inside each attempt, each shown as a wait ("Claude asked Sylvia to slow down, retrying…" for a 429, or the time of the next try for a wait of a minute or more); Sylvia's relaunches sit on top, inside one hour for the whole Claude request, attempts and waits together, whatever the failure, with the 10 retries and 3 timeouts still capping it; the page shows "Can't reach <provider>, retrying…" with Stop throughout each wait, as it does for a compaction summary's retries; once a chunk has arrived, a failure ends the turn with the Retry card (a character reply with its error, the text kept) | OpenCode `model-retry.ts`: the same 10, 2–10 s, `MAX_TIMEOUT_RETRIES` 3, `UNREACHABLE_WINDOW` one hour at up to 30 s (`UNREACHABLE_GAP_MAX`), and its retry loop covers the stream; Claude Code retries 10 (`CLAUDE_CODE_MAX_RETRIES`); Codex 4 request / 5 stream (`DEFAULT_STREAM_MAX_RETRIES`, `model-provider-info/src/lib.rs`) | changed (#789 A3): was 3 retries; Ollama 1, `opencode_go` 2, Anthropic 4. Streams retried before their first chunk (#789 B2b): were never retried. A ChatGPT runtime that failed before its first chunk (#1030): was never retried, so a few seconds without a network ended the turn. A Claude step that Claude Code ended with a connection failure (#1031): was a `ProviderError`, never retried by Sylvia, and its own retries were not shown. A busy service (#1196): ended a streamed reply at once on most connections, and one that stayed busy was described as a network or allowance problem |
| `SILENCE_SECONDS`, `RESPONSE_START_SECONDS` | `sylvia-provider` `types.rs` (`TimeoutConfig`, `ProviderRequest::new`); every request the GM, Builder, character chat and compaction send | 900 s of silence before a reply and between chunks; a hosted stream's headers within 300 s. A character reply has no deadline for the whole reply | OpenCode 300 s to headers and 900 s between chunks (`DEFAULT_CHUNK_TIMEOUT_MS`, [`provider.ts`](https://github.com/anomalyco/opencode/blob/3c193711eb/packages/core/src/provider.ts)); Claude Code 10 min to headers (`API_TIMEOUT_MS`), 5 min idle (`API_FORCE_IDLE_TIMEOUT`); Codex 300 s idle | changed (#789 A3): was 120 s (GM, Builder, character chat), 60 s for a whole compaction summary, and 600 s for a whole character reply |
| `LOCAL_SILENCE_SECONDS` | `sylvia-provider` `types.rs`, `openai_compat.rs` | 1,800 s to the first byte and between chunks, for a local preset (Ollama, LM Studio, llama.cpp, vLLM, LocalAI) at any address; nothing bounds a reply that is still streaming | Cline gives Ollama 300 s for the reply to start and no bound once it streams ([`ollama.ts`](https://github.com/cline/cline/blob/fa6a3452b8/sdk/packages/llms/src/providers/vendors/ollama.ts)); OpenCode waits 900 s between chunks by default ([`provider.ts`](https://github.com/anomalyco/opencode/blob/3c193711eb/packages/core/src/provider.ts)). Longer here because Ollama holds a tool call back until it is all written: qwen3:14b partly on CPU wrote 1.4 s per token, so a 1,000-token call is silent for about 23 minutes | added (#768) |
| `TEST_TIMEOUT_SECONDS` | `sylvia-agent` `builder/ruleset_tools.rs` | 120 s for one Ruleset test run | Codex and Claude Code time-limit tool commands and return the timeout to the model | keep: the model receives the timeout as a tool result |
| `MISTAKE_LIMIT` (GM corrections) | `sylvia-agent` `provider_turn/mistakes.rs` | 3 mistakes in a row of any kind (2 corrections); a round that makes progress clears the count, and the third asks the player (`provider_turn_needs_player`), or, once the closing scene is shown, ends the reply with a note of what wasn't saved. The same limit bounds the request for an out-of-character answer after that scene, which then ends without one | Cline asks the user at `CLI_DEFAULT_MAX_CONSECUTIVE_MISTAKES = 3` (`MistakeTracker`); Claude Code, Codex and OpenCode return tool errors to the model; OpenCode's `doom_loop` asks | changed (#789 B1): was empty reply 2, repeated reply 2, prose instead of a required call 3, Campaign File not settled 3, rejected calls 5, each counted on its own; tool syntax written as text and an abandoned correction ended the turn at once |
| `MAX_PROVISIONAL_SESSION_CHARS` | `sylvia-agent` `session_loop/campaign.rs` | 256,000 characters of streamed reply | none caps a reply beyond the model's own output limit | removed (#789 B1) |
| `MAX_GM_SYSTEM_PROMPT_BYTES`, `MAX_CAMPAIGN_PLAN_BYTES` | `sylvia-agent` `provider_session/context.rs`; `sylvia-owner` `campaigns/common.rs`, `sessions/run_control.rs` | 1 MB | none refuses a prompt on size; the server and compaction decide. Codex caps user input at the boundary (`MAX_USER_INPUT_TEXT_CHARS`) | removed from prompt assembly (`context.rs`) and the admitted Plan (`run_control.rs`); the Plan import bound in `campaigns/common.rs` kept (#789 B1) |
| `IDENTICAL_FAILURES`, `IDENTICAL_ROUNDS` | `sylvia-agent` `builder/runner.rs` | same failing round 3×, same round 6×; a failed tool (an unreadable reference among them) goes back to the model | OpenCode `doom_loop` (3 identical calls) asks the user; Cline asks | changed (#789 B3): the card asks "Keep trying, or stop here?" (was an explanation only); an unreadable reference no longer ends the turn (was at once if oversized or damaged, else at the third failed read) |
| `MAX_OUTPUT_LIMIT_CONTINUATIONS`, `MAX_PAUSE_CONTINUATIONS` | `sylvia-agent` `builder/runner.rs` | 3 and 8 | Cline asks at its mistake limit | changed (#789 B3): kept; at either the card asks "Keep trying, or stop here?" (was an explanation, and none for the pause) |
| `MAX_SEARCHES`, `MAX_READS` | `sylvia-agent` `builder/tools/research/mod.rs` | 150 searches, 400 page reads per build | Anthropic's web search tool `max_uses`; returned to the model as a tool result | keep |
| `MAX_USER_TEXT_CHARS` | `sylvia-owner` `sessions/common.rs`, `campaigns/guided.rs` | 131,072 characters of player text | Codex `MAX_USER_INPUT_TEXT_CHARS` (1,048,576) | keep |
| `MAX_TEXT` | page `character-chat.js` | 8,000 characters per character-chat message | as above | keep |
| `NO_RULESET_MAX_COMPANIONS` | page `campaign-construction.js` | 5 companions in a No Ruleset setup | a game-setup choice, not a harness limit | keep |

Sending while the GM works (page `play-loop.js`, "Stop or finish the current model turn
first") is also on this list. Claude Code and Codex queue the message instead (#789 B2).

## Resource and safety bounds

| Limit | Where | Value | Why |
| --- | --- | --- | --- |
| `VERSION_CHECK_LIMIT` | `sylvia-provider` `claude/process.rs` | 10 s | How long Sylvia waits for `claude --version`: in Settings and install, and once per installed copy before a step. Before a step, no answer within it lets the step go ahead and Claude Code's own start decides; it refuses nothing there (#967) |
| `MAX_RESULT_SIZE_CHARS` | `sylvia-provider` `claude/transcript.rs` | 500,000 characters | Not Sylvia's: Claude Code's documented ceiling for `anthropic/maxResultSizeChars`, which every tool Sylvia lists declares so its results reach the model as text. A result over it is still sent and recorded (Audit and runtime log); Sylvia refuses nothing (#970) |
| `TOOL_OUTPUT_TOKEN_LIMIT` | `sylvia-provider` `chatgpt/process.rs` | 125,000 tokens | Not Sylvia's: Codex's `tool_output_token_limit`, the budget it cuts each tool result to before the model reads it (its default for current models is 10,000). Sylvia sets it to about the 500,000 bytes a Claude sign-in GM receives whole. A result Codex would still cut is sent and recorded (Audit and runtime log); Sylvia refuses nothing (#971) |
| `MAX_CONSECUTIVE_CONNECTION_ERRORS` | `sylvia-provider` `anthropic.rs`, `openai_compat.rs` | 3 | Recycles the connection pool after repeated connection failures; refuses nothing |
| `KEPT_THREAD_LIMIT`, `ABANDONED_REPORT_LIMIT` | `sylvia-provider` `chatgpt/thread.rs` | 4, 64 | Kept ChatGPT threads and remembered abandoned ones |
| `KEPT_PROCESS_LIMIT` | `sylvia-provider` `claude/process.rs` | 4 | Kept Claude Code processes |
| `MAX_BYTES_PER_TOKEN` | `sylvia-provider` `token_estimate.rs`, `openai_compat.rs` | 8 bytes per token | The most a server's reported usage may teach the token estimate; real tokenizers give about 4. On a local server, a reply whose prompt counts above it came from a cut prompt: it is not trusted, and Retry compacts |
| `CALL_TIMEOUT` | `sylvia-provider` `chatgpt/account.rs`, `chatgpt/mod.rs` | 30 s | Account and catalog calls to the local Codex app server, not model replies |
| `CATALOG_LIMIT` | `sylvia-provider` `chatgpt/account.rs` | 8 MB | Size of a model catalog response |
| `RUNTIME_TEXT_LIMIT`, `RUNTIME_ERRORS_LISTED`, `REACHABILITY_SECONDS` | `sylvia-provider` `runtime_text.rs`, `chatgpt/mod.rs` | 300 characters, 8, 5 s | A Codex or Claude Code runtime's error text kept (scrubbed) in the lifecycle audit or the `claude/runtime_error` audit, the errors one receipt lists, and the one `HEAD https://chatgpt.com/` that judges an unreachable network after a fresh runtime's connection failure; none refuses anything |
| `MAX_BINARY_BYTES`, `INSTALL_TIMEOUTS` | `sylvia-provider` `claude/install.rs` | 2 GB; connect 30 s, read 60 s | Downloading Sylvia's copy of Claude Code |
| `MAX_FRAME_BYTES`, `EVENT_LIMIT` | `sylvia-provider` `claude/process.rs` | 8 MB, 1,024 | One frame and buffered events from the Claude runtime |
| `NOTIFICATION_LIMIT` | `sylvia-provider` `chatgpt/process.rs` | 8,192 | Buffered Codex app-server notifications |
| `GEMINI_CLIENT_TIMEOUTS` | `sylvia-provider` `factory.rs` | 600 s | Backstop only; the Gemini provider applies the request's own timeout |
| `SPAN_LIMIT` | `sylvia-provider` `lifecycle.rs` | 24 | Spans kept for diagnostics |
| `RESPONSE_LIMIT`, `MODEL_LIMIT`, `PAGE_LIMIT` | `sylvia-provider` `config/discovery.rs` | 32 MB, 100,000 models, 200 per page | Size of a model-list response |
| `HEADER_COUNT_LIMIT`, `SESSION_SPEED_LIMIT` | `sylvia-provider` `config/provider_writes.rs` | 16 headers, 500 entries | Size of a saved connection's settings |
| `STREAM_LIMIT` | `sylvia-provider` `config/validation.rs` | 1 MB | Connection test response size |
| `SECRET_BYTE_LIMIT` | `sylvia-provider` `config/protection/mod.rs` | 128 KB | Size of a protected credential |
| `MAX_MEMORY_RECORDS`, `MAX_MEMORY_BYTES` | `sylvia-agent` `campaign_memory.rs` | 128 records, 48 KB | Planning: which memory goes in the request. The model can search the rest |
| `MODEL_ID_LIMIT`, `MODEL_NAME_LIMIT` | `sylvia-agent` `provider_resolver.rs` | 256, 128 characters | Validation of a saved model identity |
| `INLINE_LIMIT`, `SUMMARY_LIMIT` | `sylvia-agent` `tool_loader.rs`, `working_context.rs` | 700 and 240 characters; 12,000 | Planning: how much of a tool or summary goes inline |
| `MAX_SECTION_BYTES`, `MAX_DRAFT_BYTES`, `MAX_DEPTH` | `sylvia-agent` `builder/character_profile_tools.rs`, `character_tools.rs` | 64 KB, 256 KB, 32 | Size of a Builder character draft, returned to the model as a tool error |
| `MAX_BATCH`, `MAX_ALTERNATIVES` | `sylvia-agent` `builder/no_ruleset_tools.rs` | 50, 3 | Size of one No Ruleset tool call, returned to the model as a tool error |
| `TITLE_LIMIT` | `sylvia-agent` `builder/title.rs` | 56 characters | Display length of a Builder title |
| `SPEAKER_NAME_MAX_LENGTH`, `MAX_SETTING_SOURCE_EXCERPT_CHARS`, `DEFAULT_MAXIMUM_BYTES` | `sylvia-agent` `provider_session/` | 80; 2,000; 64 KB | Size of one speaker name, setting excerpt or package read in the request |
| `RELEASE_IDLE_TIMEOUT` | `sylvia-agent` `provider_session/request.rs` | 5 s | Releasing an idle request slot |
| `MAX_SNAPSHOT_BYTES`, `MAX_STORAGE_BYTES`, `MAX_RECORDS`, `MAX_AGE_SECONDS`, `RETRY_INTERVAL`, `CLOSE_WAIT`, `MAX_REPORT_TEXT`, `MAX_REPORT_BYTES`, `MAX_CLIENT_FAULT_DELTA`, `MAX_COUNT` | `sylvia-owner` `diagnostics.rs` | (see file) | Local diagnostics storage and support reports |
| `DEFAULT_ATTACHMENT_LEASE_SECONDS`, `DEFAULT_INITIAL_ATTACHMENT_LEASE_SECONDS`, `DEFAULT_DISCONNECT_GRACE_SECONDS` | `sylvia-owner` `leases.rs` | 15 s, 120 s before the page's first beat; then 30 s | How long a page may be silent before it counts as away, and how long a reply then goes on without it. The page beats every 2 s, and a beat is answered however busy Sylvia is, so neither wait measures the computer's speed. An open page that is late with a beat loses nothing: the reply goes on, and the next beat takes it back |
| `CANCELLED_LIMIT` | `sylvia-owner` `display_reads.rs` | 128 | Remembered cancelled reads |
| `MAX_MESSAGE_BYTES` | `sylvia-owner` `protocol.rs` | 64 MB | One owner protocol message |
| `ARCHIVE_LIMIT` | `sylvia-owner` `ruleset_test_worker.rs` | 128 MB | A Ruleset test archive |
| `PAINTED_HOLD`, `LOADED_FALLBACK`, `MAIN_WINDOW_FALLBACK` | desktop host `src-tauri` `splash/mod.rs`, `lib.rs` | 250 ms; 2 s; 30 s | The hand-over from the "Starting Sylvia…" window to the main window. The main window is shown when its page has loaded; the starting window stays up until the page says it has painted its first frame (`main_window_painted`) plus `PAINTED_HOLD`, which covers Windows' fade-in of the newly shown main window, or until `LOADED_FALLBACK` after the load if the page never says so. `MAIN_WINDOW_FALLBACK` shows the main window and closes the starting window when the page never finishes loading. Refuses nothing (#950) |
| `MAX_PACKAGE_BYTES`, `PLAN_BUNDLE_BYTE_LIMIT` | `sylvia-owner` `commands/packages.rs` | 48 MB; the Plan bundle limit | Package and Plan bundle imports |
| `MAX_ADMIN_AUDIT_VIEW_BYTES` | `sylvia-owner` `commands/providers.rs` | 256 KB | One record in the live audit view |
| `MAX_SESSIONS`, `MAX_QUESTIONS`, `MAX_TEXT` | `sylvia-owner` `desktop_update/drafts.rs` | 128, 256, 256 KB | Drafts kept across a desktop update |
| `TIMEOUT`, `MAX_REDIRECTIONS`, `MAX_REPEATS` | `sylvia-owner` `desktop_update/https.rs`, `dictation/download.rs` | 20 s; 5 or 10; 2 or 4 | Update and dictation-model downloads |
| `MAX_RELEASE_URL`, `MANIFEST_LIMIT`, `ARTIFACT_LIMIT`, `EXPANDED_LIMIT`, `MAX_RECOVERY_STARTS` | `sylvia-owner` `desktop_update/` | (see files) | Update manifest, download and recovery bounds |
| `MAX_SECONDS`, `MAX_LENGTH` | `sylvia-owner` `dictation/` | 120 s, 448 tokens | One dictation recording and its transcript |
| `MAX_BYTES`, `MAX_UPLOAD_BYTES`, `MAX_UPLOAD_PARAMS_BYTES` | `sylvia-owner` `webui/mod.rs` | 64 MB, 48 MB, 16 KB | Remote WebUI request sizes |
| `STOP_ANSWER_SECONDS` | `sylvia-owner` `webui/mod.rs` | 5 s | How long one Stop request in the browser version waits before it answers that Sylvia is still saving and the page asks again. Nothing is ended when it passes: Stop waits for the save however long it takes. Also how long the host stays for a page that has not heard the outcome yet |
| `UNUSED_OWNER_EXIT_SECONDS` | `sylvia-owner` `webui/mod.rs` | 25 s | How long an owner that never became ready, or was never served, may take to leave before it is ended |
| `YIELDING_SAVE_TIMEOUT` | `sylvia-store` `work.rs` | 30 s | How long a press waits for the one message Sylvia's own work on the chat has already begun to save: as long as every save waits for the database (`BUSY_TIMEOUT`), so the press is never refused sooner than its own save would be |
| `EFFECTS_READY_TIMEOUT_MS` | page `panel-host.js` | 2 s | Waiting for panel effects before showing a panel |

The WebUI's login rate limit (5 a minute) and its 32 remote sessions are security bounds in
`webui/host.rs`.
