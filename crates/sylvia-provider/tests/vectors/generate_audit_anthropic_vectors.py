"""Write audit_anthropic_vectors.json: the Python test-suite audit's Anthropic cases.

Run from the repository root with the snapshot's interpreter:

    .venv/Scripts/python.exe -I crates/sylvia-provider/tests/vectors/generate_audit_anthropic_vectors.py

The situations Python's own tests check (`test_anthropic_current_models.py`,
`test_alpha_09_provider_management.py`) that lane 5's `generate_anthropic_vectors.py` does not
reach, recorded with that generator's own request and stream runners (imported, unchanged):

- requests: the forced tool choice and temperature for each Claude model id the tests name,
  with one tool and with several (`tool_choice="required"`, `temperature=0`); MiniMax M3 and
  Claude thinking left off by default and kept when given; native assistant content (thinking,
  text, tool use) replayed in order;
- streams: a `content_block_start` carrying its initial thinking text, a streamed
  `redacted_thinking` block kept in the native content, and each native stop after visible text
  (`test_provider_recovery_reasons.py`).

Reference tooling only; retired with the Python source.
"""

from __future__ import annotations

import asyncio
import json
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import generate_anthropic_vectors as lane5  # noqa: E402

OUTPUT = HERE / "audit_anthropic_vectors.json"


def tool(name: str) -> dict:
    return {"type": "function", "function": {"name": name, "description": "Synthetic operation.",
                                             "parameters": {"type": "object", "properties": {}}}}


ONE_TOOL = [tool("update_campaign_file")]
SEVERAL_TOOLS = [tool("update_campaign_file"), tool("roll_check"), tool("read_source")]
DOOR = [{"role": "user", "content": "I open the door."}]
# `test_anthropic_current_models.py`'s model ids: current Claude models (and unknown or newer
# ids, which take the safe side), models that accept both, and models that accept forcing only.
MODELS = ["claude-opus-5-5", "claude-sonnet-5-5", "claude-fable-5-2", "claude-fable-5-1",
          "claude-mythos-5-2", "claude-opus-6", "claude-opus-5-5-20261201", "anthropic/claude-sonnet-5-5",
          "claude-sonnet-4-6", "claude-opus-4-6", "claude-haiku-4-5-20251001", "minimax-m3",
          "claude-opus-5", "claude-sonnet-5", "claude-haiku-5-5"]
NATIVE = [{"type": "thinking", "thinking": "Synthetic thought", "signature": "opaque-signature"},
          {"type": "text", "text": "Checking."},
          {"type": "tool_use", "id": "call-1", "name": "read_counter", "input": {}}]


def request_cases() -> list[dict]:
    cases = []
    for model in MODELS:
        for label, tools in (("one-tool", ONE_TOOL), ("several-tools", SEVERAL_TOOLS)):
            cases.append({"name": f"forcing-{model}-{label}", "model": model, "messages": DOOR,
                          "tools": tools, "stream": True,
                          "kwargs": {"max_tokens": 4096, "tool_choice": "required", "temperature": 0}})
    synthetic = [{"role": "user", "content": "Synthetic protocol test"}]
    for model, thinking in (("minimax-m3", None), ("minimax-m3", {"type": "adaptive"}),
                            ("claude-test", None), ("claude-test", {"type": "enabled", "budget_tokens": 1024})):
        kwargs = {"thinking": thinking} if thinking is not None else {}
        cases.append({"name": f"thinking-{model}-{'given' if thinking else 'default'}", "model": model,
                      "messages": synthetic, "tools": [], "stream": True, "kwargs": kwargs})
    cases.append({"name": "native-content-round-trip", "model": "minimax-m3", "tools": [], "stream": True,
                  "messages": [{"role": "assistant", "content": None, "anthropic_content": NATIVE},
                               {"role": "tool", "tool_call_id": "call-1", "content": '{"counter":35}'}],
                  "kwargs": {}})
    return cases


def stream_cases() -> list[dict]:
    return [
        {"name": "initial-thinking-and-text", "pieces": [lane5.events(
            {"type": "content_block_start", "index": 0,
             "content_block": {"type": "thinking", "thinking": "Initial thought", "signature": ""}},
            {"type": "content_block_stop", "index": 0},
            {"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": "Initial text"}},
            {"type": "content_block_stop", "index": 1},
            {"type": "message_delta", "delta": {"stop_reason": "end_turn"}}, {"type": "message_stop"})]},
        # `test_provider_recovery_reasons.py`: a native stop streamed on its own, after visible text:
        # the context window (a `context_length` finish) and a paused turn (refused).
        *({"name": f"stop-{label}", "pieces": [lane5.events(
            {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}},
            {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Already visible"}},
            {"type": "content_block_stop", "index": 0},
            {"type": "message_delta", "delta": {"stop_reason": stop}}, {"type": "message_stop"})]}
          for label, stop in (("context-window", "model_context_window_exceeded"), ("pause-turn", "pause_turn"),
                              ("refusal", "refusal"), ("max-tokens", "max_tokens"))),
        {"name": "redacted-thinking", "pieces": [lane5.events(
            {"type": "content_block_start", "index": 0,
             "content_block": {"type": "redacted_thinking", "data": "opaque-redacted-data"}},
            {"type": "content_block_stop", "index": 0},
            {"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": "Done."}},
            {"type": "content_block_stop", "index": 1},
            {"type": "message_delta", "delta": {"stop_reason": "end_turn"}}, {"type": "message_stop"})]},
    ]


async def main_async() -> dict:
    os.environ.pop("SYLVIA_GM_CONTEXT_MODE", None)
    return {
        "tools": lane5.TOOLS, "messages": lane5.MESSAGES,
        "requests": [await lane5.run_request(case) for case in request_cases()],
        "streams": [await lane5.run_stream(case) for case in stream_cases()],
    }


def main() -> int:
    vectors = asyncio.run(main_async())
    OUTPUT.write_text(json.dumps(vectors, indent=1, ensure_ascii=True) + "\n", encoding="utf-8", newline="\n")
    print(len(vectors["requests"]), "requests,", len(vectors["streams"]), "streams")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
