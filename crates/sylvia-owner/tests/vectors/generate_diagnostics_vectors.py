"""Generate diagnostics_vectors.<platform>.json: local diagnostics against test_local_diagnostics.py.

Run with the snapshot's own interpreter, from the repository root:

    PYTHONHASHSEED=0 .venv/Scripts/python.exe -I crates/sylvia-owner/tests/vectors/generate_diagnostics_vectors.py

Each case runs steps against `LocalDiagnostics` with an injected clock and records what they return:
rows and reports from `preview`, saves, and the diagnostics files once the writer has finished. Random
identifiers (record ids, sessions, preview ids) are aliased in order of appearance. Writer faults go
through the test-only fault plan (fault_plan.py here, sylvia-owner's `fault-plan` feature in Rust); a
case using one runs in Rust only with that feature. The interrupted-replace and abrupt-death cases
seed the files a real Python child leaves when it exits at that point, exactly as the tests make them.

The files the writer saves are text, so their bytes follow the platform's line endings: run it on
each platform (Windows with the snapshot's uv environment, Linux with the reference CPython 3.12.3),
which writes diagnostics_vectors.windows.json or diagnostics_vectors.linux.json.

This script is reference tooling for the port and is retired with the Python source.
"""

from __future__ import annotations

import base64
import json
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path.insert(0, str(ROOT / "src"))
sys.path.insert(0, str(HERE))

from sylvia_gm.interfaces import _local_diagnostics as local  # noqa: E402
import fault_plan  # noqa: E402

OUTPUT = HERE / f"diagnostics_vectors.{'windows' if sys.platform == 'win32' else 'linux'}.json"
HEX = re.compile(r"[0-9a-f]{32}")
START = 1_800_000_000.0
PRIVATE_ERROR = "PRIVATE-CREDENTIAL C:\\Private\\name"


def outcome(call):
    try:
        return {"ok": call()}
    except ValueError as error:
        return {"error": str(error)}


def files_of(root: Path) -> dict[str, list]:
    """Each diagnostics file as its lines, parsed where they are JSON."""
    found = {}
    for path in sorted(root.rglob("*")):
        if path.is_file():
            rows = []
            for line in path.read_bytes().decode("utf-8", errors="replace").splitlines():
                try:
                    rows.append(json.loads(line))
                except ValueError:
                    rows.append({"text": line[:120]})
            found[path.relative_to(root).as_posix()] = rows
    return found


def run(case):
    folder = Path(tempfile.mkdtemp(prefix="sylvia-diag-vectors-")).resolve()
    now = [case.get("clock", START)]
    instance = None
    previews = {}
    results = []
    disarm = fault_plan.arm([])
    try:
        for relative, raw in case.get("seed", {}).items():
            path = folder / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(base64.b64decode(raw))
        for step in case["steps"]:
            name = step["op"]
            if name == "new":
                instance = local.LocalDiagnostics(folder, clock=lambda: now[0])
                result = None
            elif name == "advance":
                now[0] += step["seconds"]
                result = None
            elif name == "record":
                ids = []
                for _ in range(step.get("times", 1)):
                    now[0] += step.get("advance", 0)
                    ids.append(instance.record(step["event"], **step.get("fields", {})))
                result = ids[0]
            elif name == "rows":
                content = instance.preview(kind="app_problem", reproduction="", feedback="")["content"]
                result = json.loads(content)["diagnostics"]
            elif name == "preview":
                preview = instance.preview(kind=step.get("kind", "app_problem"),
                                           reproduction=step.get("reproduction", ""),
                                           feedback=step.get("feedback", ""))
                previews[step.get("save", "preview")] = preview["preview_id"]
                result = json.loads(preview["content"])
            elif name == "save":
                result = outcome(lambda: instance.save(previews[step["preview"]], folder / step["path"]))
            elif name == "wait_storage":
                deadline = time.monotonic() + 10
                while True:
                    content = instance.preview(kind="app_problem", reproduction="", feedback="")["content"]
                    status = json.loads(content)["storage_status"]
                    if status == step["status"] or time.monotonic() > deadline:
                        break
                    time.sleep(0.01)
                result = status
            elif name == "close":
                instance.close()
                result = None
            elif name == "files":
                result = files_of(folder)
            elif name == "write":
                path = folder / step["path"]
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(step["text"].encode())
                result = None
            elif name == "inject_private":
                # The legacy test's second step: private fields on the first row, then a partial line.
                path = folder / "diagnostics/runtime.jsonl"
                rows = [json.loads(line) for line in path.read_text().splitlines()]
                rows[0].update(prompt="PRIVATE", nested={"token": "PRIVATE"}, error_type="PRIVATE")
                path.write_text("\n".join(json.dumps(row) for row in rows) + '\n{"partial":\n'
                                + "[" * 2000 + "]" * 2000)
                result = None
            elif name == "fault":
                disarm()
                disarm = fault_plan.arm(fault_plan.resolve(step["faults"], folder))
                result = None
            elif name == "clear_faults":
                disarm()
                result = None
            else:
                raise ValueError(name)
            results.append({"op": name, "result": result})
    finally:
        disarm()
        if instance is not None:
            instance.close()
        shutil.rmtree(folder, ignore_errors=True)
    return alias(results)


def without_platform(value):
    """Every `platform` value as "<platform>": the machine's own OS (G-DIA-7 checks the names)."""
    if isinstance(value, dict):
        return {key: "<platform>" if key == "platform" else without_platform(item) for key, item in value.items()}
    if isinstance(value, list):
        return [without_platform(item) for item in value]
    return value


def alias(value):
    text = json.dumps(without_platform(value), sort_keys=True, ensure_ascii=False)
    seen: dict[str, str] = {}
    return json.loads(HEX.sub(lambda match: seen.setdefault(match[0], f"<id:{len(seen) + 1}>"), text))


def crashed_state(script: str, prepare=None) -> tuple[dict[str, str], float]:
    """The diagnostics files a real Python child leaves when it exits abruptly, and the time."""
    folder = Path(tempfile.mkdtemp(prefix="sylvia-diag-crash-")).resolve()
    try:
        if prepare:
            prepare(folder)
        environment_path = str(ROOT / "src")
        subprocess.run([sys.executable, "-c", f"import sys; sys.path.insert(0, {environment_path!r})\n" + script,
                        str(folder)], check=False)
        seed = {path.relative_to(folder).as_posix(): base64.b64encode(path.read_bytes()).decode()
                for path in sorted(folder.rglob("*")) if path.is_file()}
        return seed, time.time()
    finally:
        shutil.rmtree(folder)


INTERRUPTED_REPLACE = """
import os, sys, threading
from pathlib import Path
from sylvia_gm.interfaces import _local_diagnostics as local
written = threading.Event()
def interrupted_replace(source, target):
    written.set()
    os._exit(37)
local.os.replace = interrupted_replace
diagnostics = local.LocalDiagnostics(Path(sys.argv[1]))
written.wait(10)
raise RuntimeError('checkpoint did not execute')
"""

ABRUPT_DEATH = """
import os, sys, time
from pathlib import Path
from sylvia_gm.interfaces._local_diagnostics import LocalDiagnostics
diagnostics = LocalDiagnostics(Path(sys.argv[1]))
while diagnostics._persisted < 1:
    time.sleep(.01)
os._exit(38)
"""


def committed_snapshot(folder: Path) -> None:
    initial = local.LocalDiagnostics(folder)
    initial.record("command_completed", operation="campaign_index")
    initial.close()


def cases():
    error = {"operation": "execute_action", "outcome": "error", "error_code": "command_rejected",
             "error_type": "CommandRejected"}
    player = {"operation": "execute_player_action", "outcome": "error", "error_code": "internal_error"}
    yield {"name": "repeat counts, ranges, rotation and expiry (G-DIA-2)", "steps": [
        {"op": "write", "path": "campaigns/kept.txt", "text": "synthetic saved campaign"},
        {"op": "write", "path": "deliberate-audit-export.json", "text": "synthetic deliberate trace"},
        {"op": "new"},
        {"op": "record", "event": "command_completed", "fields": error},
        {"op": "advance", "seconds": 10},
        {"op": "record", "event": "command_completed", "fields": error, "times": 20_000},
        {"op": "rows"},
        {"op": "record", "event": "command_completed", "fields": player, "times": 2000, "advance": 60},
        {"op": "rows"},
        {"op": "record", "event": "command_completed", "fields": player},
        {"op": "advance", "seconds": local.MAX_AGE_SECONDS + 1},
        {"op": "rows"},
        {"op": "record", "event": "command_completed", "fields": {"operation": "campaign_index"}},
        {"op": "close"}, {"op": "files"}]}
    yield {"name": "legacy, oversize, partial and unapproved fields never enter reports (G-DIA-6)", "steps": [
        {"op": "write", "path": "diagnostics/runtime.jsonl",
         "text": '{"event":"owner_started","prompt":"PRIVATE"}\n' + "x" * local.MAX_SNAPSHOT_BYTES},
        {"op": "write", "path": "diagnostics/runtime.previous.jsonl", "text": "PRIVATE legacy backup"},
        {"op": "new"}, {"op": "close"}, {"op": "files"}, {"op": "inject_private"},
        {"op": "new"}, {"op": "rows"}, {"op": "close"}, {"op": "files"}]}
    yield {"name": "a failed save keeps the preview and omits the OS error (G-DIA-1)", "steps": [
        {"op": "new"}, {"op": "preview", "reproduction": "Reproduction", "save": "report"},
        {"op": "write", "path": "selected.json", "text": "previous report"},
        {"op": "fault", "faults": [{"point": "diagnostics.replace", "target": "selected.json", "exact": True}]},
        {"op": "save", "preview": "report", "path": "selected.json"}, {"op": "clear_faults"},
        {"op": "save", "preview": "report", "path": "selected.json"}, {"op": "close"}, {"op": "files"}]}
    yield {"name": "a failing writer never blocks capture (G-DIA-3)", "steps": [
        {"op": "fault", "faults": [{"point": "diagnostics.write", "target": "diagnostics"}]},
        {"op": "new"},
        {"op": "record", "event": "command_completed", "times": 10_000,
         "fields": {"operation": "execute_action", "outcome": "error", "error_code": "internal_error"}},
        {"op": "wait_storage", "status": "unavailable"}, {"op": "rows"}, {"op": "close"}, {"op": "files"}]}
    yield {"name": "a writer that cannot start keeps memory diagnostics (G-DIA-5)", "steps": [
        {"op": "fault", "faults": [{"point": "diagnostics.writer_start", "target": "diagnostics",
                                    "error": "runtime"}]},
        {"op": "new"}, {"op": "record", "event": "command_completed", "fields": {"operation": "campaign_index"}},
        {"op": "preview"}, {"op": "close"}, {"op": "files"}]}
    seed, clock = crashed_state(INTERRUPTED_REPLACE, committed_snapshot)
    yield {"name": "an interrupted atomic replace keeps the committed snapshot (G-DIA-4)", "seed": seed,
           "clock": clock, "steps": [{"op": "files"}, {"op": "new"}, {"op": "rows"}, {"op": "close"}, {"op": "files"}]}
    seed, clock = crashed_state(ABRUPT_DEATH)
    yield {"name": "an abrupt death is categorised on restart (G-DIA-8)", "seed": seed, "clock": clock,
           "steps": [{"op": "new"}, {"op": "rows"}, {"op": "close"}, {"op": "files"}]}


def main() -> None:
    vectors = {"python": sys.version.split()[0], "cases": []}
    for case in cases():
        vectors["cases"].append({**case, "recorded": run(case)})
    OUTPUT.write_text(json.dumps(vectors, indent=1, ensure_ascii=True) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
