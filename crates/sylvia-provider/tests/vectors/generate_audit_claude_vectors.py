"""Python test audit (lane 4): ClaudeProvider cases beyond lane 5's provider vectors.

Run with the snapshot's own interpreter, from the repository root, on Windows:

    .venv/Scripts/python.exe -I crates/sylvia-provider/tests/vectors/generate_audit_claude_vectors.py

Reuses lane 5's `generate_claude_provider_vectors.py` (the scripted Claude Code
`claude_standin.py`, the fixed clock and ids, the views, the audit recorder and the script helpers)
without changing it. Each run case may also:

- name the model as `test_claude_runtime.model(name)` does (`claude-runtime/<name>`, the name as
  the wire id), and set figures on it before the provider is built and after;
- send a step with `generate` instead of `generate_stream`, and with its own timeout;
- run without an installed copy.

It records the figures after construction and after each step (the configured ones too). It also
records `prepare_request` for further histories, and `native_environment` for inherited
environments carrying the variables the runtime must not see.

The cases come from `test_claude_runtime.py`'s situations those vectors do not reach. Writes
`audit_claude_vectors.json`. Reference tooling only; retired with the Python source.
"""

from __future__ import annotations

import asyncio
import json
import os
import shutil
import sys
import tempfile
import types
from pathlib import Path, PureWindowsPath

sys.path.insert(0, str(Path(__file__).parent))

import generate_claude_provider_vectors as lane5  # noqa: E402
from sylvia_gm.provider import _claude, _claude_kept, _claude_runtime  # noqa: E402
from sylvia_gm.provider._base import ModelInfo  # noqa: E402

OUTPUT = Path(__file__).with_name("audit_claude_vectors.json")
FIGURES = (*lane5.FIGURES, "configured_context_window")
M, NAMES, TOOLS = lane5.M, lane5.NAMES, lane5.TOOLS
SYSTEM, USER, CALL, RESULT = lane5.SYSTEM, lane5.USER, lane5.CALL, lane5.RESULT
HISTORY = [SYSTEM, USER, CALL, RESULT]

# ── Script pieces ────────────────────────────────────────────────────────────────────────

stream, control, handshake, narration, result = lane5.stream, lane5.control, lane5.handshake, lane5.narration, lane5.result


def refusal(**fields):
    """`{"type": "result", "subtype": "error_during_execution", "is_error": True, **fields}`."""
    return {"emit": {"type": "result", "subtype": "error_during_execution", "is_error": True, **fields}}


TOO_LONG = refusal(errors=["prompt is too long"])


def call(fragments=('{"n": 2}',), name="mcp__sylvia__roll", text="Rolling.", stop=True):
    """A call streamed with the given argument fragments (none, empty ones, split JSON)."""
    events = [
        stream({"type": "message_start", "message": {"id": "msg_c", "model": M, "usage": {"input_tokens": 12}}}),
        stream({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        stream({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}),
        stream({"type": "content_block_stop", "index": 0}),
        stream({"type": "content_block_start", "index": 1,
                "content_block": {"type": "tool_use", "id": "toolu_1", "name": name, "input": {}}}),
        *(stream({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": part}})
          for part in fragments),
        stream({"type": "content_block_stop", "index": 1}),
        stream({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 6}}),
    ]
    return events + ([stream({"type": "message_stop"})] if stop else [])


def tool_call(name="roll", arguments=None):
    return lane5.tool_call(name, arguments)


def usage_record(model_usage, text="Open."):
    """A narrated reply's result naming the windows Claude Code used (`narrated` in the test)."""
    return {"emit": {"type": "result", "subtype": "success", "is_error": False, "result": text,
                     "usage": {"input_tokens": 10, "output_tokens": 4}, "modelUsage": model_usage}}


def narrated(windows, init_model=M, rows=None):
    """`test_claude_runtime.narrated`: each model's row names its window (`rows` given whole)."""
    usage = {name: {"inputTokens": 10, "outputTokens": 4, "contextWindow": window} for name, window in windows.items()}
    return handshake(NAMES, model=init_model) + narration("Open.") + [usage_record(usage if rows is None else rows)]


def step(messages=None, operation="generate", tools=TOOLS, timeout=20):
    return {"messages": [SYSTEM, USER] if messages is None else messages, "tools": tools,
            "operation": operation, "timeout": timeout}


SAVED = lambda window: {"configured_context_window": window, "context_window": window,  # noqa: E731
                        "context_window_source": "user_configured"}

CASES = [
    # Figures: a listed name from construction, an unlisted one unknown until reported.
    {"name": "listed-figures", "model": "opus", "runs": [narrated({M: 1_000_000})], "steps": [step()]},
    {"name": "unlisted-reported", "model": "custom", "runs": [narrated({M: 1_000_000})], "steps": [step(HISTORY)]},
    # A saved allowance caps the documented window and cannot raise it.
    *({"name": f"saved-allowance-{saved}", "model": "opus", "before": SAVED(saved), "runs": [], "steps": []}
      for saved in (200_000, 999_999, 2_000_000)),
    {"name": "saved-runtime-window", "model": "opus", "runs": [], "steps": [], "before": {
        "runtime_context_window": 400_000, "context_window": 400_000, "runtime_context_source": "runtime_reported",
        "context_window_source": "runtime_reported", "runtime_context_observed_at": "2026-11-01T00:00:00+00:00"}},
    # A GM turn of tool calls keeps the documented window.
    {"name": "tool-call-steps", "model": "opus", "steps": [step(), step()],
     "runs": [handshake(NAMES) + call(("",)) + [tool_call(arguments={})]] * 2},
    # Refusals as too long.
    {"name": "refusal-withdraws-documented", "model": "opus", "steps": [step(HISTORY)] * 3,
     "runs": [handshake(NAMES) + [TOO_LONG], handshake(NAMES) + [TOO_LONG], narrated({M: 1_000_000})]},
    {"name": "refusal-withdraws-reported", "model": "custom", "steps": [step(HISTORY)] * 3,
     "runs": [narrated({M: 1_000_000}), handshake(NAMES) + [TOO_LONG], narrated({M: 1_000_000})]},
    {"name": "refusal-keeps-saved", "model": "custom", "after": SAVED(600_000), "steps": [step(HISTORY)] * 3,
     "runs": [handshake(NAMES) + [TOO_LONG], narrated({M: 1_000_000}), handshake(NAMES) + [TOO_LONG]]},
    # The reported window: a saved allowance still caps it; only a plain figure for the model in use.
    {"name": "saved-caps-reported", "model": "custom", "after": SAVED(200_000), "steps": [step(HISTORY)],
     "runs": [narrated({M: 1_000_000})]},
    {"name": "audited-without-price", "model": "opus", "steps": [step(HISTORY)], "runs": [
        narrated({}, rows={M: {"inputTokens": 10, "outputTokens": 4, "contextWindow": 1_000_000, "costUSD": 0.25,
                               "webSearchRequests": "none"}, "not-a-row": "ignored"})]},
    *({"name": f"plain-figure-{label}", "model": "custom", "steps": [step(HISTORY)],
       "runs": [narrated(reported, init_model=init)]}
      for label, reported, init in (
          ("selected-of-two", {"claude-haiku-5-5": 200_000, M: 1_000_000}, M),
          ("unselected-of-two", {"claude-haiku-5-5": 200_000, M: 1_000_000}, None),
          ("zero", {M: 0}, M), ("bool", {M: True}, M), ("text", {M: "1000000"}, M), ("none", {}, M))),
    # Operations without arguments, however their fragments arrive.
    *({"name": f"no-arguments-{label}", "model": "opus", "steps": [step()],
       "runs": [handshake(NAMES) + call(fragments) + [tool_call(arguments={})]]}
      for label, fragments in (("none", ()), ("two-empty", ("", "")), ("braces", ("{}",)), ("split", ("{", "}")))),
    # Refused responses, each naming the check that refused it.
    {"name": "refused-arguments-not-json", "model": "opus", "steps": [step()],
     "runs": [handshake(NAMES) + call(("{",)) + [tool_call(arguments={})]]},
    {"name": "refused-unannounced-arguments", "model": "opus", "steps": [step()],
     "runs": [handshake(NAMES) + call(("",)) + [tool_call(arguments={"extra": 1})]]},
    {"name": "refused-denied", "model": "opus", "steps": [step()],
     "runs": [handshake(NAMES) + call(("",)) + [{"emit": {
         "type": "result", "subtype": "success", "is_error": False, "result": "",
         "permission_denials": [{"tool_name": "mcp__sylvia__roll", "tool_input": {"x": "y"}}]}}]]},
    {"name": "refused-other-tools", "model": "opus", "steps": [step()], "runs": [handshake(["Bash"])]},
    {"name": "refused-builtin-call", "model": "opus", "steps": [step()],
     "runs": [handshake(NAMES) + call() + [tool_call("Bash", {})]]},
    # Native failures, mapped safely and never resent.
    *({"name": f"failure-{label}", "model": "opus", "steps": [step()], "runs": [handshake(NAMES) + [event]]}
      for label, event in (
          ("401", refusal(api_error_status=401)), ("404", refusal(api_error_status=404)),
          ("rate-limit-event", {"emit": {"type": "rate_limit_event", "rate_limit_info": {"status": "rejected"}}}),
          ("too-long", TOO_LONG), ("private-text", refusal(errors=["private data and sk-secret"])))),
    # Usage without an estimated bill.
    {"name": "usage-without-bill", "model": "opus", "steps": [step(HISTORY)], "runs": [
        handshake(NAMES) + narration("Open.") + [{"emit": {
            "type": "result", "subtype": "success", "is_error": False, "result": "Open.", "total_cost_usd": 300,
            "usage": {"input_tokens": 10, "cache_read_input_tokens": 20, "cache_creation_input_tokens": 3,
                      "output_tokens": 4}}}]]},
    # Signed thinking, with the call admitted before the message's last event.
    {"name": "signed-thinking", "model": "opus", "steps": [step()], "runs": [handshake(NAMES) + [
        stream({"type": "message_start", "message": {"id": "msg_t", "model": M, "usage": {"input_tokens": 5}}}),
        stream({"type": "content_block_start", "index": 0,
                "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
        stream({"type": "content_block_delta", "index": 0,
                "delta": {"type": "thinking_delta", "thinking": "private native reasoning"}}),
        stream({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "signed-value"}}),
        stream({"type": "content_block_stop", "index": 0}),
        stream({"type": "content_block_start", "index": 1,
                "content_block": {"type": "tool_use", "id": "toolu_1", "name": "mcp__sylvia__roll", "input": {}}}),
        stream({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": '{"n": 2}'}}),
        stream({"type": "content_block_stop", "index": 1}),
        tool_call(),
        stream({"type": "message_stop"})]]},
    # A silent runtime: the step's timeout.
    {"name": "silent-timeout", "model": "opus", "steps": [step(timeout=1)], "runs": [handshake(NAMES)]},
    # No installed copy: setup is asked for, nothing else is used.
    {"name": "no-runtime", "model": "opus", "no_runtime": True, "steps": [step()], "runs": []},
]

# ── prepare_request and native_environment ──────────────────────────────────────────────

PREPARE = [
    {"name": "unknown-role", "messages": [{"role": "surprise", "content": "private"}], "tools": None},
    {"name": "player-command", "messages": [*HISTORY, {"role": "user", "content": "/fast"}], "tools": TOOLS},
    {"name": "application-only", "messages": [
        {"role": "user", "_application_data": True, "content": "Application-owned source"}], "tools": None},
]

WINDOWS_ENVIRON = {
    "SYSTEMROOT": "C:\\Windows", "PATH": "C:\\Windows\\system32", "USERPROFILE": "C:\\Users\\dev",
    "ANTHROPIC_API_KEY": "do-not-forward", "CLAUDE_CODE_OAUTH_TOKEN": "do-not-forward",
    "ANTHROPIC_PROFILE": "do-not-forward", "CLAUDE_CONFIG_DIR": "the-persons-own-profile",
    "ANTHROPIC_CONFIG_DIR": "the-persons-own-console-profile", "CLAUDE_CODE_SIMPLE": "1",
}
LINUX_ENVIRON = {k: v for k, v in WINDOWS_ENVIRON.items() if k not in {"SYSTEMROOT", "USERPROFILE"}} | {
    "PATH": "/usr/bin", "HOME": "/home/dev"}


def environments() -> list[dict]:
    out = []
    original_os, original_sys = _claude_runtime.os, _claude_runtime.sys
    try:
        for name, platform, environ, home in (
                ("windows", "win32", WINDOWS_ENVIRON, PureWindowsPath("C:\\Users\\dev\\AppData\\Local\\Sylvia GM\\claude")),
                ("linux", "linux", LINUX_ENVIRON, Path("/home/dev/.local/share/sylvia-gm/claude").as_posix())):
            _claude_runtime.os = types.SimpleNamespace(environ=dict(environ))
            _claude_runtime.sys = types.SimpleNamespace(platform=platform)
            from pathlib import PurePosixPath
            home_path = home if isinstance(home, PureWindowsPath) else PurePosixPath(home)
            result = _claude_runtime.native_environment(home_path)
            out.append({"name": name, "environ": list(environ.items()), "home": str(home_path),
                        "separator": "\\" if platform == "win32" else "/", "linux": platform == "linux",
                        "windows": platform == "win32", "environment": list(result.items())})
    finally:
        _claude_runtime.os, _claude_runtime.sys = original_os, original_sys
    return out


WORKSPACE = PureWindowsPath(r"C:\Sylvia\claude-runtime\workspace")


def prepare(case: dict) -> dict:
    """As lane 5's `generate_claude_vectors.run_prepare`, for the model the test names (`opus`)."""
    lane5.reset_ids()
    try:
        system, records, prompt, tools = _claude.prepare_request(case["messages"], case["tools"], "opus", WORKSPACE)
        return {**case, "system": system, "records": records, "prompt": prompt, "native_tools": tools}
    except Exception as exc:  # noqa: BLE001
        return {**case, "error": [type(exc).__name__, str(exc)]}


# ── Running ──────────────────────────────────────────────────────────────────────────────

def model(name: str) -> ModelInfo:
    """`test_claude_runtime.model(name)`."""
    return ModelInfo(id=f"claude-runtime/{name}", name="Claude", provider_name="Claude",
                     provider_key="claude_runtime", provider_mode="subscription", transport="claude_code",
                     provider_model_id=name, max_output_tokens=None)


def figures(info: ModelInfo) -> dict:
    return {name: getattr(info, name) for name in FIGURES}


async def run_case(case: dict, base: Path) -> dict:
    lane5.reset_ids()
    home = (base / case["name"]).resolve() / "claude-runtime"
    home.mkdir(parents=True)
    (home / "standin.json").write_text(json.dumps({"runs": case["runs"]}), encoding="utf-8")
    os.environ["SYLVIA_CLAUDE_PROCESS"] = "per-step"
    info = model(case["model"])
    for field, value in case.get("before", {}).items():
        setattr(info, field, value)
    found = _claude.find_runtime
    if case.get("no_runtime"):
        _claude.find_runtime = lambda home: None
    try:
        provider = _claude.ClaudeProvider(home, info, connection_factory=lane5.factory)
        initial = figures(provider.model_info)
        for field, value in case.get("after", {}).items():
            setattr(provider.model_info, field, value)
        recorder = lane5.Recorder()
        provider.hooks.register(recorder)
        steps = []
        for spec in case["steps"]:
            record: dict = {"chunks": [], "response": None, "error": None}
            try:
                if spec["operation"] == "generate":
                    response = await provider.generate(spec["messages"], spec["tools"], timeout=spec["timeout"])
                    record["response"] = lane5.response_view(response)
                else:
                    async for chunk in provider.generate_stream(spec["messages"], spec["tools"], timeout=spec["timeout"]):
                        record["chunks"].append(lane5.chunk_view(chunk))
            except Exception as exc:  # noqa: BLE001
                record["error"] = [type(exc).__name__, str(exc)]
            record["kept"] = len(_claude_kept.KEPT_PROCESSES)
            record["figures"] = figures(provider.model_info)
            steps.append(record)
        await provider.close()
    finally:
        _claude.find_runtime = found
    log_path = home / "standin-log.jsonl"
    log = [json.loads(line) for line in log_path.read_text(encoding="utf-8").splitlines()] if log_path.exists() else []
    files = sorted(path.relative_to(home).as_posix() for path in home.rglob("*")
                   if path.is_file() and path.name not in {"standin.json", "standin-count", "standin-log.jsonl"})
    return lane5.normalise({**case, "initial": initial, "results": steps, "audits": recorder.events,
                            "log": log, "files": files}, home)


async def run_all() -> list[dict]:
    base = Path(tempfile.mkdtemp(prefix="sylvia-audit-claude-"))
    try:
        return [await run_case(case, base) for case in CASES]
    finally:
        shutil.rmtree(base, ignore_errors=True)


def main() -> int:
    if sys.platform != "win32":
        raise SystemExit("Generate these vectors on Windows; the Rust test adapts the transcript's line endings.")
    cases = asyncio.run(run_all())
    prepared = [prepare(case) for case in PREPARE]
    vectors = {"python": sys.version.split()[0], "now": lane5.FIXED_NOW, "workspace": str(WORKSPACE),
               "cases": cases, "prepare": prepared,
               "environments": environments()}
    OUTPUT.write_text(json.dumps(vectors, indent=1, ensure_ascii=True) + "\n", encoding="utf-8", newline="\n")
    for case in cases:
        print(case["name"], [(r["error"], r["figures"]["context_window"], r["figures"]["context_window_source"])
                             for r in case["results"]], case["initial"]["context_window"])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
