"""Generate small_vectors.json: desktop-update pieces the Python test audit found untested in Rust.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-owner/tests/vectors/generate_small_vectors.py

- `drafts`: `drafts.validate_drafts` on the limits and refusals of test_desktop_update_drafts.py
  (128 sessions, 256 KiB of text, 256 questions; draft_limit and the update view).
- `child_environment`: `runtime.child_environment` with each engineering override set
  (test_desktop_update_helper.py: unsupported_launch_override before any apply).
- `phases`: the persistent phase set, the empty terminal phases and the allowed moves
  (test_desktop_update_states.py).

This script is reference tooling for the port and is retired with the Python source.
"""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path

from sylvia_gm.application.desktop_update import drafts, runtime, storage
from sylvia_gm.application.desktop_update.manifest import UpdateError

OUTPUT = Path(__file__).resolve().parent / "small_vectors.json"


def outcome(call):
    try:
        value = call()
        return {"ok": value}
    except UpdateError as error:
        return {"error": [error.code, str(error)]}


def build(spec):
    """A drafts value from a compact recipe; tests/small_vectors.rs builds the same."""
    sessions = []
    for index in range(spec.get("sessions", 0)):
        questions = [{"question_key": f"q{n}", "text": "x" * spec.get("question_text", 0)}
                     for n in range(spec.get("questions", 0))]
        sessions.append({"session_id": f"s{index}", "text": "x" * spec.get("text", 0),
                         "ooc_text": "x" * spec.get("ooc_text", 0), "ooc_open": False, "questions": questions})
    if spec.get("duplicate"):
        sessions.append(dict(sessions[0]))
    value = {"format_version": spec.get("format_version", 1), "sessions": sessions}
    value.update(spec.get("extra", {}))
    return value


def drafts_cases():
    limit, text, questions = drafts.MAX_SESSIONS, drafts.MAX_TEXT, drafts.MAX_QUESTIONS
    cases = [
        ("empty", {}),
        ("one session", {"sessions": 1}),
        ("sessions at the limit", {"sessions": limit}),
        ("sessions over the limit", {"sessions": limit + 1}),
        ("text at the limit", {"sessions": 1, "text": text}),
        ("text over the limit", {"sessions": 1, "text": text + 1}),
        ("OOC text over the limit", {"sessions": 1, "ooc_text": text + 1}),
        ("questions at the limit", {"sessions": 1, "questions": questions}),
        ("questions over the limit", {"sessions": 1, "questions": questions + 1}),
        ("question text over the limit", {"sessions": 1, "questions": 1, "question_text": text + 1}),
        ("eight full sessions fit", {"sessions": 7, "text": text}),
        ("nine full sessions are over the total (draft_limit)", {"sessions": 9, "text": text}),
        ("format version true", {"format_version": True}),
        ("format version 2", {"format_version": 2}),
        ("extra field", {"extra": {"url": "https://example.com"}}),
        ("duplicate session", {"sessions": 1, "duplicate": True}),
        ("update view", {"extra": {"update_view": {"operation_id": "a" * 32, "kind": "home",
                                                   "campaign_id": None, "session_id": None}}}),
        ("update view with a campaign at home", {"extra": {"update_view": {"operation_id": "a" * 32, "kind": "home",
                                                                           "campaign_id": "c", "session_id": None}}}),
        ("update view of a session without one", {"extra": {"update_view": {"operation_id": "a" * 32, "kind": "session",
                                                                            "campaign_id": "c", "session_id": None}}}),
        ("update view with a bad operation", {"extra": {"update_view": {"operation_id": "x", "kind": "home",
                                                                        "campaign_id": None, "session_id": None}}}),
    ]
    for name, spec in cases:
        result = outcome(lambda v=build(spec): drafts.validate_drafts(v))
        yield {"name": name, "spec": spec, "result": {"ok": True} if "ok" in result else result}


def child_environment_cases():
    saved = dict(os.environ)
    try:
        for name in ("SYLVIA_GM_AUTHORITY_DATABASE", "SYLVIA_GM_OWNER_EXECUTABLE"):
            os.environ.clear()
            os.environ.update(saved)
            for other in ("SYLVIA_GM_AUTHORITY_DATABASE", "SYLVIA_GM_OWNER_EXECUTABLE"):
                os.environ.pop(other, None)
            os.environ[name] = "x"
            result = outcome(runtime.child_environment)
            yield {"name": name, "result": result if "error" in result else {"ok": "environment"}}
    finally:
        os.environ.clear()
        os.environ.update(saved)


def main() -> None:
    vectors = {
        "python": sys.version.split()[0],
        "drafts": list(drafts_cases()),
        "child_environment": list(child_environment_cases()),
        "phases": {
            "persistent": sorted(phase.value for phase in storage.PHASES),
            "empty_terminal": sorted(phase.value for phase in storage.EMPTY_TERMINAL_PHASES),
            "moves": {start.value: sorted(end.value for end in ends) for start, ends in sorted(
                storage.UPDATE_MOVES.items(), key=lambda item: item[0].value)},
        },
    }
    OUTPUT.write_text(json.dumps(vectors, indent=1, ensure_ascii=True) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
