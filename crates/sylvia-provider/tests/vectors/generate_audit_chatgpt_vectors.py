"""Python test audit (lane 4): ChatGPTProvider cases beyond lane 5's provider vectors.

Run with the snapshot's own interpreter, from the repository root, on Windows (the stand-in's
interpreter must be an .exe):

    .venv/Scripts/python.exe -I crates/sylvia-provider/tests/vectors/generate_audit_chatgpt_vectors.py

Reuses lane 5's `generate_chatgpt_provider_vectors.py` (the scripted app-server
`chatgpt_turn_standin.py`, the fixed clock, the views and the audit recorder) without changing
it. Each case may also:

- set the model's configured context figures after construction, as the Python tests do;
- send a request with `generate` instead of `generate_stream`, recording the response;
- wrap the provider in `ContextFittingProvider` and, after the requests, admit a request of a
  given size, recording the measurement.

The cases come from Python tests whose situations those vectors do not reach:

- `test_pes104_chatgpt_capacity.py`: a reported window over a configured one (mismatch noted),
  a lower configured cap kept, six invalid reported windows, a report naming another thread or
  turn (or none), and a null usage notification.

Writes `audit_chatgpt_vectors.json`. Reference tooling only; retired with the Python source.
"""

from __future__ import annotations

import asyncio
import json
import os
import shutil
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))

import generate_chatgpt_provider_vectors as lane5  # noqa: E402
from sylvia_gm.agent._context_ledger import LEDGER_REQUEST  # noqa: E402
from sylvia_gm.provider import _chatgpt  # noqa: E402
from sylvia_gm.provider._base import ModelInfo  # noqa: E402
from sylvia_gm.provider._context_fit import ContextFittingProvider  # noqa: E402

OUTPUT = Path(__file__).with_name("audit_chatgpt_vectors.json")

# The context figures read after each request (lane 5's, and the configured ones).
FIGURES = (*lane5.FIGURES, "configured_context_window", "configured_context_observed_at",
           "max_output_tokens")

# `test_pes104_chatgpt_capacity.configured_provider`: the user's configured window.
CONFIGURED = {"context_window": 262144, "context_window_source": "user_configured",
              "configured_context_window": 262144,
              "configured_context_observed_at": "2026-09-11T09:31:21+00:00",
              "max_output_tokens": 128000}


def capacity_usage(window, *, thread_id="th1", turn_id="tu1", usage=True):
    """`test_pes104_chatgpt_capacity.usage_event` on the stand-in's thread and turn."""
    figures = {"modelContextWindow": window,
               "last": {"inputTokens": 27724, "outputTokens": 172, "totalTokens": 27896}}
    return {"method": "thread/tokenUsage/updated", "params": {
        "threadId": thread_id, "turnId": turn_id, "tokenUsage": figures if usage else None}}


def capacity(name, event, *, configured=262144, admit=None):
    model = {**CONFIGURED, "context_window": configured, "configured_context_window": configured}
    case = {"name": name, "thread": "fresh", "model": model, "wrap": admit is not None,
            "steps": lane5.OPEN + [lane5.turn("tu1", [event, lane5.completed()])],
            "requests": [{**lane5.request(timeout=1), "operation": "generate"}]}
    if admit is not None:
        case["admit"] = admit
    return case


def failed(**error):
    """A failed turn with the given error object."""
    return {"method": "turn/completed", "params": {"threadId": "th1", "turn": {"id": "tu1", "status": "failed",
                                                                            "error": error}}}


def plain(text, **extra):
    """A plain request (as `test_chatgpt_*`'s synthetic histories)."""
    return {**lane5.request([{"role": "user", "content": text}]), "operation": "generate", **extra}


# Lane 5's stand-in, with one addition: a step marked `"exit": true` ends the stand-in after its
# lines are written (a runtime that stops). `audit_chatgpt_vectors.rs` plays the same.
LATE = """        for late in step.get("after", []):
            write(late)
"""
STANDIN = lane5.STANDIN.read_text(encoding="utf-8")
assert STANDIN.count(LATE) == 1
STANDIN = STANDIN.replace(LATE, LATE + """        if step.get("exit"):
            return 0
""")
# `"drop": true` ends the stand-in without replying to that step; a script's `"drop_initialize"`
# ends it at `initialize` (a connection that fails).
for old, new in (
    ("""    steps = json.loads((home / "standin.json").read_text(encoding="utf-8"))["steps"]
""", """    script = json.loads((home / "standin.json").read_text(encoding="utf-8"))
    steps = script["steps"]
"""),
    ("""        if message.get("method") == "initialize":
""", """        if message.get("method") == "initialize":
            if script.get("drop_initialize"):
                return 0
            if script.get("hold_initialize"):
                (home / "standin-held").write_text("held", encoding="utf-8")
                continue
"""),
    ("""        position_path.write_text(str(position), encoding="utf-8")
""", """        position_path.write_text(str(position), encoding="utf-8")
        if step.get("drop"):
            return 0
        if step.get("hold"):
            (home / "standin-held").write_text("held", encoding="utf-8")
            continue
"""),
):
    assert STANDIN.count(old) == 1, old
    STANDIN = STANDIN.replace(old, new)
REPLY = [lane5.delta("Fixture reply"), lane5.completed()]
CUMULATIVE = {"inputTokens": 9000, "outputTokens": 800, "totalTokens": 9800, "cachedInputTokens": 6000,
              "cacheWriteInputTokens": 3000}


def cache_usage(last, total=None, *, thread="th1"):
    """`test_provider_cache.usage_event` on the stand-in's thread and turn: `last`, `total`
    (`last` when not given) and the window, the thread named (or `None`)."""
    return {"method": "thread/tokenUsage/updated", "params": {
        "threadId": thread, "turnId": "tu1",
        "tokenUsage": {"last": last, "total": total or last, "modelContextWindow": 128000}}}
HOST_CALL = lane5.tool_call(call_id="unavailable", tool="shell", namespace="host")
ROUND_TWO = [
    # `test_pes82_chatgpt_failures.py`: a call outside Sylvia's namespace; failures carrying private
    # text; a stop after partial text.
    # The connection itself refuses a call outside Sylvia's namespace (the provider never sees it,
    # unlike the test's fake runtime, which hands the event to the provider): the turn then ends.
    {"name": "failure-host-call", "thread": "fresh",
     "steps": lane5.OPEN + [lane5.turn("tu1", [HOST_CALL]), lane5.answered([lane5.completed()])],
     "requests": [plain("Synthetic request")]},
    {"name": "failure-unexplained-private", "thread": "fresh",
     "steps": lane5.OPEN + [lane5.turn("tu1", [failed(message="PRIVATE_TRANSPORT_DETAIL")])],
     "requests": [plain("Test")]},
    {"name": "failure-capacity-private", "thread": "fresh",
     "steps": lane5.OPEN + [lane5.turn("tu1", [failed(codexErrorInfo="serverOverloaded",
                                                      message="PRIVATE_RUNTIME_DETAIL")])],
     "requests": [plain("Continue the draft.")]},
    {"name": "stop-after-partial-text", "thread": "fresh",
     "steps": lane5.OPEN + [lane5.turn("tu1", [lane5.delta("Partial")]), lane5.interrupt([])],
     "requests": [{**lane5.request([{"role": "user", "content": "Synthetic request"}]), "close_after": 1}]},
    # `test_chatgpt_auth_lifecycle.py`: a revoked account rechecked after a success; a turn
    # rejected for its sign-in, then an explicit retry; an account read refused.
    {"name": "auth-revoked-then-restored", "thread": "fresh",
     "steps": lane5.OPEN + [lane5.turn("tu1", REPLY), {"method": "account/read", "result": {"account": None}},
                            *lane5.OPEN, lane5.turn("tu1", REPLY)],
     "requests": [plain("Fictional fixture request")] * 3},
    {"name": "auth-turn-rejected-then-retried", "thread": "fresh",
     "steps": lane5.OPEN + [lane5.turn("tu1", [lane5.delta("Uncommitted fixture fragment"),
                                               failed(codexErrorInfo="other", message="HTTP 401 fixture-expired-secret")]),
                            *lane5.OPEN, lane5.turn("tu1", REPLY)],
     "requests": [plain("Fictional fixture request", options={"reasoning_effort": "xhigh"})] * 2},
    {"name": "auth-account-read-refused", "thread": "fresh",
     "steps": [{"method": "account/read", "error": {"code": -32000, "message": "HTTP 403 fixture-revoked-secret"}}],
     "requests": [{**plain("x"), "messages": []}]},
    # `test_chatgpt_lifecycle.py`: an API-key account refused before admission; a stream closed
    # before or after its terminal chunk, for a text and a tool reply.
    {"name": "lifecycle-api-key-account", "thread": "fresh",
     "steps": [{"method": "account/read", "result": {"account": {"type": "apiKey"}}}],
     "requests": [{**plain("x"), "messages": []}]},
    *({"name": f"lifecycle-close-{kind}-after-{taken}", "thread": "fresh",
       "steps": lane5.OPEN + [lane5.turn("tu1", REPLY if kind == "text" else lane5.CALLED),
                              *([] if kind == "text" else [lane5.interrupt([])])],
       "requests": [{**lane5.request([]), "close_after": taken}]}
      for kind in ("text", "tool") for taken in (1, 2)),
    # `test_chatgpt_answer_in_place.py`: closing the provider ends a waiting turn and keeps
    # nothing. (A turn that fails while its call waits is not recorded here: over real pipes,
    # whether the failure is read before the next request steers the turn is a race.)
    # `test_chatgpt_kept_thread_rules.py`: an allowance, size or capacity failure of a continued
    # stable thread, or a stall, is raised as it is, never retried on a fresh thread.
    *({"name": f"kept-continued-{label}", "thread": "stable",
       "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED),
                              lane5.interrupt([lane5.usage(), lane5.completed(status="interrupted")]),
                              lane5.READ, lane5.INJECT, lane5.turn("tu2", events)],
       "requests": [{**lane5.request(lane5.STEP1, "ex-1"), "operation": "generate"},
                    {**lane5.request(lane5.STEP2, "ex-2", timeout=timeout), "operation": "generate"}]}
      for label, events, timeout in (
          ("usage-limit", [lane5.completed("tu2", status="failed", code="usageLimitExceeded")], 20),
          ("context-window", [lane5.completed("tu2", status="failed", code="contextWindowExceeded")], 20),
          ("capacity", [lane5.completed("tu2", status="failed", code="serverOverloaded")], 20),
          ("stalled", [], 1))),
    # `test_provider_cache.py`: the cache fields' presence (absent, a measured zero, read and
    # write), the latest `last` report without summing, and cumulative-only or unowned reports.
    *({"name": f"cache-fields-{label}", "thread": "fresh",
       "steps": lane5.OPEN + [lane5.turn("tu1", [cache_usage(counts), lane5.completed()])],
       "requests": [plain("Test")]}
      for label, counts in (
          ("absent", {"inputTokens": 40, "outputTokens": 5, "totalTokens": 45}),
          ("zero", {"inputTokens": 40, "outputTokens": 5, "totalTokens": 45, "cachedInputTokens": 0,
                    "cacheWriteInputTokens": 0}),
          ("read-write", {"inputTokens": 40, "outputTokens": 5, "totalTokens": 45, "cachedInputTokens": 16,
                          "cacheWriteInputTokens": 8}))),
    {"name": "cache-latest-last", "thread": "fresh",
     "steps": lane5.OPEN + [lane5.turn("tu1", [
         *(cache_usage({"inputTokens": n, "outputTokens": 2, "totalTokens": n + 2, "cachedInputTokens": n // 2,
                        "cacheWriteInputTokens": 0}, CUMULATIVE) for n in (20, 40)),
         lane5.completed()])],
     "requests": [plain("Test")]},
    {"name": "cache-cumulative-or-unowned", "thread": "fresh",
     "steps": lane5.OPEN + [lane5.turn("tu1", [
         cache_usage(None, {"inputTokens": 40, "outputTokens": 5, "totalTokens": 45, "cachedInputTokens": 20}),
         cache_usage({"inputTokens": 40, "outputTokens": 5, "totalTokens": 45, "cachedInputTokens": 20}, thread=None),
         lane5.completed()])],
     "requests": [plain("Test")]},
    # `test_provider_cache.py`: usage for a tool call, collected by interrupting the turn (issue 78):
    # reports for another turn ignored, an interrupted turn with no report, reports read after the
    # call, a silent runtime (the bounded wait), a refused interrupt, a runtime that stops.
    {"name": "usage-interrupt-other-turn-first", "thread": "fresh",
     "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED), lane5.interrupt([
         lane5.usage("other-turn", prompt=900, cached=0, output=90),
         lane5.usage(prompt=64, cached=48, output=6), lane5.completed(status="interrupted")])],
     "requests": [plain("Test")]},
    {"name": "usage-interrupted-without-report", "thread": "fresh",
     "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED), lane5.interrupt([lane5.completed(status="interrupted")])],
     "requests": [plain("Test")]},
    {"name": "usage-after-call-drained", "thread": "fresh",
     "steps": lane5.OPEN + [lane5.turn("tu1", [*lane5.CALLED,
         cache_usage({"inputTokens": 50, "outputTokens": 5, "totalTokens": 55, "cachedInputTokens": 20,
                      "cacheWriteInputTokens": 10}),
         lane5.usage("other-turn", prompt=900, cached=0, output=90)]), lane5.interrupt([])],
     "requests": [plain("Test")]},
    {"name": "usage-silent-after-interrupt", "thread": "fresh",
     "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED), lane5.interrupt([])],
     "requests": [plain("Test")]},
    {"name": "usage-interrupt-refused", "thread": "fresh",
     "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED),
                            {"method": "turn/interrupt", "error": {"code": -32000,
                                                                   "message": "The Codex runtime rejected this operation."}}],
     "requests": [plain("Test")]},
    {"name": "usage-runtime-stops", "thread": "fresh",
     "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED), {**lane5.interrupt([]), "exit": True}],
     "requests": [plain("Test")]},
    # `test_chatgpt_cancel_boundaries.py`: an unintentional connection failure at initialize, the
    # account read or the stream stays an error with an `error` receipt, no stop requested;
    # `test_chatgpt_lifecycle.py`: a runtime that cannot start (a boot failure).
    {"name": "connection-fails-at-initialize", "thread": "fresh", "drop_initialize": True, "steps": [],
     "requests": [plain("Test")]},
    {"name": "connection-fails-at-account-read", "thread": "fresh",
     "steps": [{"method": "account/read", "drop": True}], "requests": [plain("Test")]},
    {"name": "connection-fails-in-stream", "thread": "fresh",
     "steps": lane5.OPEN + [{**lane5.turn("tu1", [lane5.delta("Fixture ")]), "exit": True}],
     "requests": [plain("Test")]},
    {"name": "boot-failure", "thread": "fresh", "missing_runtime": True, "steps": [], "requests": [plain("Test")]},
    # `test_chatgpt_kept_thread_rules.py`: events between two requests, written before the reply
    # to the second request's account read. A turn that moved on is not answered; events that only
    # describe the waiting call do not prevent its answer; a report that arrives while the turn
    # waits is the previous response's; a late end of the interrupted turn is not the next turn's;
    # events after the interrupt are cleared before the thread is kept.
    *({"name": f"moved-on-{label}", "thread": "answer",
       "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED), {**lane5.READ, "before": [event]},
                              lane5.interrupt([lane5.usage()]),
                              lane5.READ, lane5.START, lane5.INJECT,
                              lane5.turn("tu2", [lane5.delta("Fresh.", "tu2"), lane5.completed("tu2")])],
       "requests": [{**lane5.request(lane5.STEP1, "ex-1"), "operation": "generate"},
                    {**lane5.request(lane5.STEP2, "ex-2", timeout=2), "operation": "generate"}]}
      for label, event in (
          ("second-call", lane5.tool_call(request_id=9, call_id="call_2")),
          ("text", lane5.delta("Never mind, I carry on.")),
          ("reasoning", lane5.note("item/reasoning/summaryTextDelta", delta="Moving on.")),
          ("completed", lane5.completed()),
          ("error", lane5.note("error", message="tool call timed out")),
          # `test_chatgpt_answer_in_place.py`: a turn that ended (failed) while its call waited.
          ("failed", lane5.completed(status="failed")))),
    {"name": "describing-events-answered", "thread": "answer",
     "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED),
                            {**lane5.READ, "before": [
                                lane5.note("item/started", item={"type": "dynamicToolCall"}),
                                lane5.note("thread/status/changed", status="waiting")]},
                            lane5.STEER, lane5.answered([lane5.delta("A seven."), lane5.completed()])],
     "requests": [{**lane5.request(lane5.STEP1, "ex-1"), "operation": "generate"},
                  {**lane5.request(lane5.STEP2, "ex-2"), "operation": "generate"}]},
    {"name": "report-while-waiting", "thread": "answer",
     "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED),
                            {**lane5.READ, "before": [lane5.usage(prompt=100, cached=0, output=5)]},
                            lane5.STEER, lane5.answered([lane5.delta("A seven."),
                                                         lane5.usage(prompt=160, cached=150, output=5),
                                                         lane5.completed()])],
     "requests": [{**lane5.request(lane5.STEP1, "ex-1"), "operation": "generate"},
                  {**lane5.request(lane5.STEP2, "ex-2"), "operation": "generate"}]},
    {"name": "late-end-of-interrupted-turn", "thread": "stable",
     "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED),
                            lane5.interrupt([lane5.usage(), lane5.completed(status="interrupted")]),
                            {**lane5.READ, "before": [lane5.completed(status="interrupted")]}, lane5.INJECT,
                            lane5.turn("tu2", [lane5.delta("Inside.", "tu2"), lane5.completed("tu2")])],
     "requests": [{**lane5.request(lane5.STEP1, "ex-1"), "operation": "generate"},
                  {**lane5.request(lane5.STEP2, "ex-2"), "operation": "generate"}]},
    {"name": "events-after-interrupt-cleared", "thread": "stable",
     "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED),
                            lane5.interrupt([lane5.usage(), lane5.completed(status="interrupted"),
                                             lane5.note("thread/status/changed", status="idle")]),
                            lane5.READ, lane5.INJECT,
                            lane5.turn("tu2", [lane5.delta("Inside.", "tu2"), lane5.completed("tu2")])],
     "requests": [{**lane5.request(lane5.STEP1, "ex-1"), "operation": "generate"},
                  {**lane5.request(lane5.STEP2, "ex-2"), "operation": "generate"}]},
    # `test_chatgpt_stable_thread.py`: a continuation whose history injection fails (the
    # connection ends) falls back to one fresh thread, and only once: the fresh thread's injection
    # failing too is raised.
    {"name": "fresh-retry-only-once", "thread": "stable",
     "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED),
                            lane5.interrupt([lane5.usage(), lane5.completed(status="interrupted")]),
                            lane5.READ, {**lane5.INJECT, "drop": True},
                            lane5.READ, lane5.START, {**lane5.INJECT, "drop": True}],
     "requests": [{**lane5.request(lane5.STEP1, "ex-1"), "operation": "generate"},
                  {**lane5.request(lane5.STEP2, "ex-2"), "operation": "generate"}]},
    # `test_chatgpt_cancel_boundaries.py`: a direct close while a startup request waits ends the
    # request as a cancellation, not a timeout or a connection failure, with a `cancelled` receipt.
    *({"name": f"close-while-{label}-waits", "thread": "fresh", "hold_initialize": label == "initialize",
       "steps": steps, "requests": [{**plain("Test"), "close_when_held": True}]}
      for label, steps in (
          ("initialize", []),
          ("account-read", [{**lane5.READ, "hold": True}]),
          ("thread-start", [lane5.READ, {**lane5.START, "hold": True}]),
          ("inject", [lane5.READ, lane5.START, {**lane5.INJECT, "hold": True}]),
          ("turn-start", [lane5.READ, lane5.START, lane5.INJECT, {**lane5.turn("tu1", []), "hold": True}]))),
    # `test_chatgpt_stable_thread.py`: closing the provider while a continued thread's turn starts
    # leaves no child and keeps nothing.
    {"name": "close-mid-continuation", "thread": "stable",
     "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED),
                            lane5.interrupt([lane5.usage(), lane5.completed(status="interrupted")]),
                            lane5.READ, lane5.INJECT, {**lane5.turn("tu2", []), "hold": True}],
     "requests": [{**lane5.request(lane5.STEP1, "ex-1"), "operation": "generate"},
                  {**lane5.request(lane5.STEP2, "ex-2"), "operation": "generate", "close_when_held": True}]},
    # `test_chatgpt_kept_thread_rules.py`: a waiting turn whose usage was already reported closes
    # without an interrupt; a Stop between requests (`release_idle`) writes the waiting turn's
    # usage once; a request stopped while answering sends no interrupt to collect usage.
    {"name": "release-already-reported", "thread": "answer", "release": 1,
     "steps": lane5.OPEN + [lane5.turn("tu1", [lane5.usage(prompt=100, cached=0, output=5), *lane5.CALLED])],
     "requests": [{**lane5.request(lane5.STEP1, "ex-1"), "operation": "generate"}]},
    {"name": "release-twice", "thread": "answer", "release": 2,
     "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED), lane5.interrupt([lane5.usage()])],
     "requests": [{**lane5.request(lane5.STEP1, "ex-1"), "operation": "generate"}]},
    {"name": "stopped-while-answering", "thread": "answer",
     "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED), lane5.READ, lane5.STEER,
                            {**lane5.answered([]), "hold": True}],
     "requests": [{**lane5.request(lane5.STEP1, "ex-1"), "operation": "generate"},
                  {**lane5.request(lane5.STEP2, "ex-2", timeout=30), "operation": "generate",
                   "cancel_when_held": True}]},
    {"name": "answer-close-while-waiting", "thread": "answer",
     "steps": lane5.OPEN + [lane5.turn("tu1", lane5.CALLED), lane5.interrupt([])],
     "requests": [{**lane5.request(lane5.STEP1, "ex-1"), "operation": "generate"}]},
]

CASES = [
    capacity("capacity-reported-over-configured", capacity_usage(258400), admit=132000),
    capacity("capacity-lower-configured-cap-kept", capacity_usage(258400), configured=200000),
    *(capacity(f"capacity-invalid-window-{label}", capacity_usage(window))
      for label, window in (("none", None), ("true", True), ("zero", 0), ("negative", -1),
                            ("text", "258400"), ("float", 258400.5))),
    *(capacity(f"capacity-identity-{label}", capacity_usage(258400, **identity))
      for label, identity in (("another-thread", {"thread_id": "another-thread"}),
                              ("another-turn", {"turn_id": "another-turn"}),
                              ("no-thread", {"thread_id": None}),
                              ("no-turn", {"turn_id": None}))),
    capacity("capacity-null-usage", capacity_usage(258400, usage=False)),
    *ROUND_TWO,
]


async def run_case(case: dict, base: Path) -> dict:
    home = (base / case["name"]).resolve() / "chatgpt-runtime"
    (home / "workspace").mkdir(parents=True)
    (home / "workspace" / "app-server").write_text(STANDIN, encoding="utf-8")
    (home / "standin.json").write_text(json.dumps({"steps": case["steps"],
                                                   "drop_initialize": case.get("drop_initialize", False),
                                                   "hold_initialize": case.get("hold_initialize", False)}),
                                       encoding="utf-8")
    os.environ["SYLVIA_CHATGPT_THREAD"] = case["thread"]
    info = ModelInfo(id="chatgpt_subscription/gpt-6-sol", name="GPT-6 Sol", provider_name="ChatGPT",
                     provider_key="chatgpt_subscription", provider_mode="subscription",
                     transport="codex_app_server", max_output_tokens=None)
    executable = home.parent / "runtime" / "missing.exe" if case.get("missing_runtime") else Path(sys.executable)
    provider = _chatgpt.ChatGPTProvider(home, info, executable=executable)
    # The Python tests set the configured figures on the provider's model after construction.
    for field, value in case.get("model", {}).items():
        setattr(provider.model_info, field, value)
    recorder = lane5.Recorder()
    provider.hooks.register(recorder)
    used = ContextFittingProvider(provider) if case.get("wrap") else provider
    steps = []
    for spec in case["requests"]:
        LEDGER_REQUEST.set(spec["marked"] if spec["marked"] is not None else False)
        step: dict = {"chunks": [], "response": None, "error": None}
        try:
            if spec.get("cancel_when_held"):
                # The player's Stop: the request's task cancelled while the stand-in holds a reply.
                task = asyncio.ensure_future(used.generate(spec["messages"], lane5.TOOLS,
                                                           timeout=spec["timeout"], **spec["options"]))
                for _ in range(2000):
                    if (home / "standin-held").exists() or task.done():
                        break
                    await asyncio.sleep(0.01)
                task.cancel()
                try:
                    await task
                except asyncio.CancelledError:
                    step["error"] = ["dropped", ""]
            elif spec.get("close_when_held"):
                # The provider closed directly while a startup request waits on the stand-in.
                task = asyncio.ensure_future(used.generate(spec["messages"], lane5.TOOLS,
                                                           timeout=spec["timeout"], **spec["options"]))
                for _ in range(2000):
                    if (home / "standin-held").exists() or task.done():
                        break
                    await asyncio.sleep(0.01)
                await provider.close()
                step["response"] = lane5.response_view(await task)
            elif spec.get("operation") == "generate":
                response = await used.generate(spec["messages"], lane5.TOOLS, timeout=spec["timeout"],
                                               **spec["options"])
                step["response"] = lane5.response_view(response)
            else:
                stream = used.generate_stream(spec["messages"], lane5.TOOLS, timeout=spec["timeout"],
                                              **spec["options"])
                try:
                    async for chunk in stream:
                        step["chunks"].append(lane5.chunk_view(chunk))
                        if len(step["chunks"]) == spec.get("close_after"):
                            break
                finally:
                    await stream.aclose()
        except BaseException as exc:  # noqa: BLE001
            step["error"] = [type(exc).__name__, str(exc)]
        step["kept"] = len(_chatgpt._KEPT_THREADS)
        step["figures"] = {name: getattr(provider.model_info, name) for name in FIGURES}
        steps.append(step)
    for _ in range(case.get("release", 0)):
        await provider.release_idle()
    admission = None
    if case.get("admit") is not None:
        measured = used.admit_request([{"role": "user", "content": "x" * case["admit"]}])
        admission = measured.projection()
    await provider.close()
    kept_after_close = len(_chatgpt._KEPT_THREADS)
    _chatgpt._KEPT_THREADS.close_all()
    log_path = home / "standin-log.jsonl"
    log = ([json.loads(line) for line in log_path.read_text(encoding="utf-8").splitlines()]
           if log_path.exists() else [])
    return {**case, "results": steps, "admission": admission, "kept_after_close": kept_after_close,
            "audits": lane5.normalise(recorder.events), "log": log}


async def run_all() -> list[dict]:
    base = Path(tempfile.mkdtemp(prefix="sylvia-audit-chatgpt-"))
    try:
        return [await run_case(case, base) for case in CASES]
    finally:
        shutil.rmtree(base, ignore_errors=True)


def main() -> int:
    if sys.platform != "win32":
        raise SystemExit("Generate these vectors on Windows, where the stand-in's interpreter is an .exe.")
    cases = asyncio.run(run_all())
    OUTPUT.write_text(json.dumps({"python": sys.version.split()[0], "now": lane5.FIXED_NOW, "cases": cases},
                                 indent=1, ensure_ascii=True) + "\n", encoding="utf-8", newline="\n")
    for case in cases:
        print(case["name"], [(step["error"], step["figures"]["context_window"],
                              step["figures"]["runtime_context_window"],
                              step["figures"]["configured_runtime_mismatch"]) for step in case["results"]],
              sum(1 for line in case["log"] if "unexpected" in line))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
