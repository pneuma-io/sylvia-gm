"""Generate small_vectors.json: desktop-update pieces the Python test audit found untested in Rust.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-owner/tests/vectors/generate_small_vectors.py

- `drafts`: `drafts.validate_drafts` on the limits and refusals of test_desktop_update_drafts.py
  (128 sessions, 256 KiB of text, 256 questions; draft_limit and the update view).
- `child_environment`: `runtime.child_environment` with each engineering override set
  (test_desktop_update_helper.py: unsupported_launch_override before any apply).
- `phases`: the persistent phase set, the empty terminal phases and the allowed moves
  (test_desktop_update_states.py).
- `draft_write_fault`: a draft save whose write fails (the fault plan's `drafts.atomic_receipt`, as
  test_desktop_update_drafts.py patches it) keeps the previous snapshot.
- `path_safety`: `ensure_directory` and `_copy` through a real directory alias (a junction on
  Windows), a nested owned folder twice, and a relative path (test_desktop_update_path_safety.py).
- `os_names`: `_local_diagnostics._platform()["os"]` for each `sys.platform` of
  test_local_diagnostics.py, beside the Rust `target_os` that stands for it (none for cygwin).
- `recovery_reads`: `recovery_service._read` on request lines built from a recipe (padding,
  shape, newline), around its 64 KiB bound (test_desktop_update_recovery_service.py: the size is
  bounded before JSON decode).

This script is reference tooling for the port and is retired with the Python source.
"""

from __future__ import annotations

import io
import json
import os
import sys
import tempfile
from pathlib import Path

from sylvia_gm.application.desktop_update import drafts, recovery_service, runtime, storage
from sylvia_gm.application.desktop_update.manifest import UpdateError

sys.path.insert(0, str(Path(__file__).resolve().parent))
import fault_plan  # noqa: E402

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


DRAFT = {"format_version": 1, "sessions": [{
    "session_id": "builder-fictional", "text": "Fictional unsent action", "ooc_text": "Keep private",
    "ooc_open": True, "questions": [{"question_key": "question-1", "text": "A monk"}]}]}


def draft_write_fault():
    second = json.loads(json.dumps(DRAFT))
    second["sessions"][0]["session_id"] = "second"
    with tempfile.TemporaryDirectory() as folder:
        store = drafts.DraftStore(Path(folder))
        first = outcome(lambda: store.save(DRAFT))
        disarm = fault_plan.arm([{"point": "drafts.atomic_receipt", "target": str(store.path), "exact": True,
                                  "error": "update", "code": "journal_failed",
                                  "message": "Controlled disk-full failure"}])
        try:
            failed = outcome(lambda: store.save(second))
        finally:
            disarm()
        return {"first": first, "second": second, "failed": failed, "loaded": outcome(store.load)}


def path_safety():
    import hashlib
    from sylvia_gm.application.desktop_update.manifest import PayloadFile
    from sylvia_gm.application.desktop_update.replacement import _copy
    from sylvia_gm.application.desktop_update.storage import ensure_directory
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    from generate_preparation_vectors import make_alias
    cases = {}
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder).resolve()
        outside = folder / "outside"
        outside.mkdir()
        (outside / "sentinel").write_bytes(b"unchanged")
        make_alias(folder / "alias", outside)
        cases["mkdir through an alias"] = outcome(lambda: ensure_directory(folder / "alias" / "newdir" / "nested"))
        source = folder / "source"
        source.write_bytes(b"inert payload")
        row = PayloadFile("copied", 13, hashlib.sha256(b"inert payload").hexdigest())
        cases["copy through an alias"] = outcome(lambda: _copy(source, folder / "alias" / "newdir" / "copied", row))
        cases["outside afterwards"] = sorted(path.name for path in outside.iterdir())
        cases["nested owned folder"] = [outcome(lambda: ensure_directory(folder / "owned" / "nested")),
                                        outcome(lambda: ensure_directory(folder / "owned" / "nested"))]
        cases["relative path"] = outcome(lambda: ensure_directory(Path("relative-unsafe")))
        os.rmdir(folder / "alias") if os.name == "nt" else (folder / "alias").unlink()
    return cases


def os_names():
    from sylvia_gm.interfaces import _local_diagnostics as local
    pairs = [("win32", "windows"), ("linux", "linux"), ("darwin", "macos"), ("freebsd14", "freebsd"),
             ("cygwin", None)]
    saved = local.sys.platform
    rows = []
    try:
        for python, rust in pairs:
            local.sys.platform = python
            name = local._platform()["os"]
            rows.append({"python": python, "rust": rust, "os": name})
    finally:
        local.sys.platform = saved
    return rows


def recovery_line(spec):
    """A request line from a recipe; tests/small_vectors.rs builds the same."""
    pad = "x" * spec["pad"]
    body = {"object": '{"text":"' + pad + '"}', "array": '["' + pad + '"]', "broken": '{"text":"' + pad}[spec["shape"]]
    return body + ("\n" if spec["newline"] else "")


def recovery_read_cases():
    specs = [
        {"pad": 0, "shape": "object", "newline": True},
        {"pad": 65536 - 12, "shape": "object", "newline": True},  # exactly 64 KiB with its newline
        {"pad": 65536 - 11, "shape": "object", "newline": True},  # one byte over
        {"pad": 65536, "shape": "object", "newline": True},  # the Python test's line
        {"pad": 4, "shape": "object", "newline": False},
        {"pad": 4, "shape": "array", "newline": True},
        {"pad": 4, "shape": "broken", "newline": True},
    ]
    for spec in specs:
        line = recovery_line(spec)
        yield {"spec": spec, "bytes": len(line.encode()),
               "result": outcome(lambda: recovery_service._read(io.StringIO(line)) is not None)}


def main() -> None:
    vectors = {
        "python": sys.version.split()[0],
        "drafts": list(drafts_cases()),
        "child_environment": list(child_environment_cases()),
        "recovery_reads": list(recovery_read_cases()),
        "draft_write_fault": draft_write_fault(),
        "path_safety": path_safety(),
        "os_names": os_names(),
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
