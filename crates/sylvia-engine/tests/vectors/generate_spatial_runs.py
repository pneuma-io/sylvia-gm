"""Record every spatial call Python's tests make, and what the frozen Python answers, for
sylvia-engine's `spatial_runs` replay.

Run with the snapshot's own interpreter, from the repository root, on each platform:

    .venv/Scripts/python.exe -I crates/sylvia-engine/tests/vectors/generate_spatial_runs.py

(`.venv/bin/python` on Linux.) It writes `spatial_runs.<platform>.json.gz`, because float
geometry goes through the platform C library (`sin`, `cos`, `atan2`, `hypot`) in Python as in
Rust. Reference tooling for the port, retired with the Python source.

The tests in `crates/sylvia-app/tests/vectors/package_mechanic_runs.tests.txt` run under pytest
with this file as a plugin, in `SHARDS` processes. Every call of the public spatial operations
(`admit_spatial_scene`, `admit_spatial_query`, `admit_spatial_result`, `mutate_spatial_scene` and
`SpatialEngine.query`) whose arguments are JSON is kept once, with its answer: the admitted
payload, or the exception's class, `str()`, and a `SpatialValidationError`'s code and path. A
scene argument is kept as its payload; the call is kept only if admitting that payload again gives
the same scene, so the replay's re-admission stands for the scene the test passed. Calls that
cannot be kept are counted per test file (`skipped`), for the audit to read by hand.

`SpatialEngine.query` is kept as the scene it resolved against (its `snapshot`, or the engine's
current scene) and the request: the engine's caches never change an answer.
"""

from __future__ import annotations

import gzip
import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
PLATFORM = "windows" if sys.platform == "win32" else "linux"
# `--platform linux` merges shards recorded on another machine (`--share`) under that platform's name.
if "--platform" in sys.argv:
    PLATFORM = sys.argv[sys.argv.index("--platform") + 1]
OUTPUT = HERE / f"spatial_runs.{PLATFORM}.json.gz"
RECORDING_ENV = "SYLVIA_SPATIAL_RUNS_RECORDING"
SHARDS = int(os.environ.get("RECORDING_SHARDS", "6"))
SHARED_BYTES = 512
TESTS_FILE = ROOT / "crates/sylvia-app/tests/vectors/package_mechanic_runs.tests.txt"
RECORDED_TESTS: list[str] = [
    "tests/" + line.split("\t")[1].strip()
    for line in TESTS_FILE.read_text(encoding="utf-8").splitlines()
    if line.strip() and not line.startswith("#")
]
OPERATIONS = ("admit_spatial_scene", "admit_spatial_query", "admit_spatial_result", "mutate_spatial_scene")

os.environ.pop("SYLVIA_RUNTIME_CACHE_DIR", None)


def _digest(text: str) -> str:
    return hashlib.sha256(text.encode("ascii")).hexdigest()


# ── Recording (pytest plugin) ─────────────────────────────────────────────────────────────


def _plain(value):
    """Plain JSON for a frozen payload; `None` (with a marker) for anything else."""
    from sylvia_gm.domain.authority import thaw_json_value

    thawed = thaw_json_value(value)
    json.dumps(thawed, allow_nan=False)  # raises for anything that is not JSON
    return thawed


def _run(produce):
    """Run `produce` once: its answer as a record, and its value or exception to pass on."""
    from sylvia_gm.spatial import SpatialValidationError

    try:
        value = produce()
    except SpatialValidationError as error:
        return {"error": ["SpatialValidationError", str(error), error.code, error.path]}, None, error
    except Exception as error:  # noqa: BLE001 - every exception class is behaviour here
        return {"error": [type(error).__name__, str(error), None, None]}, None, error
    try:
        return {"ok": _plain(value.as_payload())}, value, None
    except Exception:  # noqa: BLE001 - an answer that is not JSON is not kept
        return None, value, None


def pytest_configure(config):  # noqa: ARG001 - pytest hook
    """Wrap the spatial operations wherever a loaded module holds them."""
    import importlib
    import pkgutil

    import sylvia_gm
    import sylvia_gm.spatial as spatial
    import sylvia_gm.spatial._engine as engine

    for module in pkgutil.walk_packages(sylvia_gm.__path__, "sylvia_gm."):
        try:
            importlib.import_module(module.name)
        except Exception:  # noqa: BLE001,S112 - an optional module that cannot import is not wrapped
            continue
    path = os.environ[RECORDING_ENV]
    seen: set[str] = set()
    originals = {name: getattr(spatial, name) for name in OPERATIONS}
    admit_scene = originals["admit_spatial_scene"]

    def write(test: str, kept: dict | None) -> None:
        with open(path, "a", encoding="utf-8") as sink:
            if kept is None:
                sink.write(json.dumps({"skipped": test}) + "\n")
                return
            text = json.dumps(kept, ensure_ascii=True, allow_nan=False)
            identity = _digest(text)
            if identity not in seen:
                seen.add(identity)
                sink.write(json.dumps({"call": identity, "value": kept}, ensure_ascii=True) + "\n")
            sink.write(json.dumps({"seen": identity, "test": test}) + "\n")

    def scene_payload(scene):
        payload = _plain(scene.as_payload())
        if admit_scene(payload) != scene:
            raise ValueError("this scene's payload does not admit back to it")
        return payload

    def recorded(name: str, arguments, produce):
        """Run `produce` once and keep the call when its arguments and answer are JSON."""
        test = os.environ.get("PYTEST_CURRENT_TEST", "").split(" ")[0]
        try:
            plain = arguments()
        except Exception:  # noqa: BLE001 - an argument that is not JSON: counted, not kept
            plain = None
        record, value, error = _run(produce)
        try:
            write(test, None if plain is None or record is None else {"op": name, "args": plain, "out": record})
        except Exception:  # noqa: BLE001 - recording must never change what the test sees
            import traceback

            with open(path + ".errors", "a", encoding="utf-8") as log:
                log.write(f"{test} {name}\n{traceback.format_exc()}\n")
        if error is not None:
            raise error
        return value

    def wrapped(name: str):
        original = originals[name]
        if name == "admit_spatial_scene":
            def call(value, *rest, **keywords):
                return recorded(name, lambda: [_plain(value)], lambda: original(value, *rest, **keywords))
        else:
            def call(scene, value, *rest, **keywords):
                return recorded(name, lambda: [scene_payload(scene), _plain(value)],
                                lambda: original(scene, value, *rest, **keywords))
        call.__wrapped__ = original
        return call

    replacements = {original: wrapped(name) for name, original in originals.items()}
    for module in list(sys.modules.values()):
        if module is None or not getattr(module, "__name__", "").startswith("sylvia_gm"):
            continue
        for attribute, value in list(vars(module).items()):
            replacement = replacements.get(value) if callable(value) else None
            if replacement is not None:
                setattr(module, attribute, replacement)

    query = engine.SpatialEngine.query

    def engine_query(self, request, *arguments, **keywords):
        def scene():
            # `SpatialEngine.snapshot` is a property: the engine's current scene.
            snapshot = keywords.get("snapshot", arguments[0] if arguments else None)
            return snapshot if snapshot is not None else self.snapshot

        # Everything the recording reads is inside `recorded`'s guard: it never changes the call.
        return recorded("engine_query", lambda: [scene_payload(scene()), _plain(request)],
                        lambda: query(self, request, *arguments, **keywords))

    engine.SpatialEngine.query = engine_query


# ── Merging ────────────────────────────────────────────────────────────────────────────────


def intern(value: object, shared: dict) -> object:
    """Each object or list kept once in `shared`, at any depth, as `{"__shared__": key}`."""
    if isinstance(value, dict):
        value = {key: intern(item, shared) for key, item in value.items()}
    elif isinstance(value, list):
        value = [intern(item, shared) for item in value]
    else:
        return value
    # Hashed in its own key order: two equal values in different orders are different records.
    text = json.dumps(value, ensure_ascii=True, separators=(",", ":"))
    if len(text) <= SHARED_BYTES:
        return value
    key = hashlib.sha256(text.encode()).hexdigest()[:24]
    shared[key] = value
    return {"__shared__": key}



import pytest  # noqa: E402 - the hook marker below


@pytest.hookimpl(hookwrapper=True, trylast=True)
def pytest_runtest_teardown(item, nextitem):  # noqa: ARG001 - pytest hook
    """Delete a finished test's `tmp_path` at once, so a long recording never fills the disk."""
    yield
    import shutil

    path = getattr(item, "funcargs", {}).get("tmp_path")
    if path is not None:
        shutil.rmtree(path, ignore_errors=True)


def main() -> None:
    import shutil

    if "--from" in sys.argv:
        # Merge what another run recorded (`generate_package_mechanic_runs.py --with-spatial <dir>`, or
        # the `--share` runs' shard files gathered in one folder).
        work = Path(sys.argv[sys.argv.index("--from") + 1])
        shards = sorted(work.glob("shard-*.jsonl"))
        merge(work, [path.stem[len("shard-"):] for path in shards], logs=False)
        return
    work = ROOT / ".spatial-runs-recording"
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir()
    # `--share I/N`: record only every N-th test file from the I-th (1-based), in `SHARDS` processes,
    # and keep the shard files for a later `--from` merge (one machine of a split run).
    share = sys.argv[sys.argv.index("--share") + 1] if "--share" in sys.argv else None
    # `RECORDING_ONLY` (a comma list of test files) records only those.
    only = [test for test in (os.environ.get("RECORDING_ONLY") or "").split(",") if test]
    tests_here = only or RECORDED_TESTS
    if share is not None:
        number, count = (int(part) for part in share.split("/"))
        tests_here = tests_here[number - 1::count]
    # An empty shard would run pytest with no paths, that is, the whole suite.
    shards = [tests for tests in (tests_here[index::SHARDS] for index in range(SHARDS)) if tests]
    processes = []
    for index, tests in enumerate(shards):
        name = f"{share.split('/')[0]}-{index}" if share is not None else str(index)
        environment = {**os.environ, RECORDING_ENV: str(work / f"shard-{name}.jsonl"), "PYTHONPATH": str(HERE)}
        log = open(work / f"shard-{name}.log", "w", encoding="utf-8")  # noqa: SIM115 - closed below
        processes.append((subprocess.Popen(
            [sys.executable, "-m", "pytest", "-q", "-p", "generate_spatial_runs", "-p", "no:cacheprovider",
             f"--basetemp={work / f'pytest-{index}'}", *tests],
            cwd=ROOT, env=environment, stdout=log, stderr=subprocess.STDOUT), log))
    for process, log in processes:
        process.wait()
        log.close()
    if share is not None:
        for path in sorted(work.glob("shard-*.log")):
            tail = path.read_text(encoding="utf-8").strip().splitlines()[-1:]
            print(f"{path.stem}: {tail[0] if tail else '(no output)'}", flush=True)
        for path in work.glob("pytest-*"):
            shutil.rmtree(path, ignore_errors=True)
        return
    merge(work, [str(index) for index in range(len(shards))], logs=True)
    shutil.rmtree(work, ignore_errors=True)


def merge(work: Path, shard_names: list[str], logs: bool) -> None:
    """Merge the shards' recordings into `OUTPUT`."""
    calls: dict[str, dict] = {}
    tests: dict[str, set[str]] = {}
    skipped: dict[str, int] = {}
    for index in shard_names:
        if logs:
            tail = (work / f"shard-{index}.log").read_text(encoding="utf-8").strip().splitlines()[-1:]
            print(f"shard {index}: {tail[0] if tail else '(no output)'}", flush=True)
        sink = work / f"shard-{index}.jsonl"
        if not sink.exists():
            continue
        for line in sink.read_text(encoding="utf-8").splitlines():
            entry = json.loads(line)
            if "call" in entry:
                calls[entry["call"]] = entry["value"]
            elif "skipped" in entry:
                skipped[entry["skipped"]] = skipped.get(entry["skipped"], 0) + 1
            else:
                tests.setdefault(entry["seen"], set()).add(entry["test"])
    shared: dict = {}
    cases = [{"identity": key, "tests": sorted(tests.get(key, ())), "op": calls[key]["op"],
              "args": intern(calls[key]["args"], shared), "out": intern(calls[key]["out"], shared)}
             for key in sorted(calls)]
    document = {"python": sys.version.split()[0], "platform": PLATFORM, "shared": dict(sorted(shared.items())),
                "skipped": dict(sorted(skipped.items())), "cases": cases}
    data = (json.dumps(document, ensure_ascii=True, separators=(",", ":"), allow_nan=False) + "\n").encode("ascii")
    with open(OUTPUT, "wb") as raw, gzip.GzipFile(fileobj=raw, mode="wb", mtime=0, filename="") as sink:
        sink.write(data)
    print(f"{len(cases)} calls, {sum(skipped.values())} skipped, {len(data) // 1024} KiB -> {OUTPUT.name} "
          f"({OUTPUT.stat().st_size // 1024} KiB)")


if __name__ == "__main__":
    main()
