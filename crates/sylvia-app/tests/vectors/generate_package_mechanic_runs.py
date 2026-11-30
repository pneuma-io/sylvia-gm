"""Record every package mechanic context Python's package-rules tests reach, and what the frozen
Python gives for each, for sylvia-app's `package_mechanic_runs` replay.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-app/tests/vectors/generate_package_mechanic_runs.py --record
    .venv/Scripts/python.exe -I crates/sylvia-app/tests/vectors/generate_package_mechanic_runs.py

(`.venv/bin/python` on Linux.) Reference tooling for the port, retired with the Python source.

`--record` runs `RECORDED_TESTS` under pytest with this file as a plugin, in `SHARDS` processes at
once. Every call of a mechanic that `materialize_package_mechanic` returned is kept, the
authority's own calls (`AuthorityOwner._package_tool`) included, with the test that made it; a
context is kept once however many tests reach it. The kept inputs go to
`package_mechanic_runs.inputs.json`.

The default run replays each kept input on its own in a fresh mechanic, through
`generate_package_mechanic_vectors.run`, with that generator's patches (Python's set iteration
sorted, `shuffle` keeping order, as the Rust test does), and writes
`package_mechanic_runs.json`: the inputs, each with Python's record and the test files that
reached it. Large states and outcomes are kept by SHA-256, as in `package_mechanic_vectors`.

`RECORDED_TESTS` is the lane 2 test audit's list of package-rules files
(`docs/rust-port/test-audit/lane-2.md`).
"""

from __future__ import annotations

import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
OUTPUT = HERE / "package_mechanic_runs.json.gz"
# Objects and lists over this many bytes of JSON are kept once, by an order-sensitive hash.
SHARED_BYTES = 512
# A runtime other than the shipped ones is kept up to this size; a context on a larger one (a test's
# edited copy of SRD Lite) is counted in `skipped` for the audit to read by hand.
RUNTIME_LIMIT = 2 * 1024 * 1024
# A larger runtime a test edited (a copy of SRD Lite, or an older Lite package) is kept as a line
# patch against the shipped SRD Lite runtime: `{"base": "srd-lite", "patch": [[start, end, hex]]}`
# replaces base bytes `start..end` with `hex`, in order.
SRD_LITE_RUNTIME = ROOT / "rulesets/srd-lite/runtime/ruleset.yaml"


def runtime_patch(runtime: bytes) -> dict:
    """`runtime` as edits of SRD Lite's runtime, by lines."""
    import difflib

    base = SRD_LITE_RUNTIME.read_bytes()
    old, new = base.splitlines(keepends=True), runtime.splitlines(keepends=True)
    offsets = [0]
    for line in old:
        offsets.append(offsets[-1] + len(line))
    patch = []
    for tag, i1, i2, j1, j2 in difflib.SequenceMatcher(None, old, new, autojunk=False).get_opcodes():
        if tag != "equal":
            patch.append([offsets[i1], offsets[i2], b"".join(new[j1:j2]).hex()])
    assert patched(patch) == runtime
    return {"base": "srd-lite", "patch": patch}


def patched(patch: list) -> bytes:
    base = SRD_LITE_RUNTIME.read_bytes()
    out, at = [], 0
    for start, end, replacement in patch:
        out.append(base[at:start])
        out.append(bytes.fromhex(replacement))
        at = end
    out.append(base[at:])
    return b"".join(out)
RECORDING_ENV = "SYLVIA_MECHANIC_RUNS_RECORDING"
SHARDS = int(os.environ.get("RECORDING_SHARDS", "6"))
# `--with-spatial <dir>`: also record the spatial calls, one file per shard in <dir>.
WITH_SPATIAL = Path(sys.argv[sys.argv.index("--with-spatial") + 1]) if "--with-spatial" in sys.argv else None
RECORDED_TESTS: list[str] = [
    "tests/" + line.split("\t")[1].strip()
    for line in (HERE / "package_mechanic_runs.tests.txt").read_text(encoding="utf-8").splitlines()
    if line.strip() and not line.startswith("#")
]

os.environ.pop("SYLVIA_RUNTIME_CACHE_DIR", None)


def _digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


# ── Recording (pytest plugin) ─────────────────────────────────────────────────────────────


def pytest_configure(config):  # noqa: ARG001 - pytest hook
    """Keep every context a package mechanic receives while Python's tests run."""
    import generate_package_mechanic_vectors as base

    import sylvia_gm.application.authority as authority
    import sylvia_gm.application.package_runtime as pr

    path = os.environ[RECORDING_ENV]
    original = pr.materialize_package_mechanic
    seen: set[str] = set()
    states: set[str] = set()
    known = set(base.known_runtimes())
    written: set[str] = set()

    def recording(**arguments):
        mechanic = original(**arguments)
        runtime = arguments["runtime_bytes"]
        runtime_digest = _digest(runtime)

        def execute(context):
            test = os.environ.get("PYTEST_CURRENT_TEST", "").split(" ")[0]
            context_json = base.context_json(context)
            state = context_json.pop("state")
            state_text = json.dumps(state, ensure_ascii=True, allow_nan=False)
            state_digest = _digest(state_text.encode("ascii"))
            context_json["state"] = {"$state": state_digest}
            item = {
                "package_id": arguments["package_id"], "package_version": arguments["package_version"],
                "package_sha256": arguments["package_sha256"],
                "declaration": base.declaration_json(arguments["declaration"]),
                "runtime_sha256": runtime_digest, "context": context_json,
            }
            text = json.dumps(item, ensure_ascii=True, allow_nan=False)
            identity = _digest(text.encode("ascii"))
            with open(path, "a", encoding="utf-8") as sink:
                if state_digest not in states:
                    states.add(state_digest)
                    sink.write(json.dumps({"state": state_digest, "value": state}, ensure_ascii=True) + "\n")
                if identity not in seen:
                    seen.add(identity)
                    if runtime_digest not in known and runtime_digest not in written:
                        written.add(runtime_digest)
                        if len(runtime) <= RUNTIME_LIMIT:
                            sink.write(json.dumps({"runtime": runtime_digest, "hex": runtime.hex()}) + "\n")
                        else:
                            # The patch takes minutes, so the merge makes it from the bytes.
                            Path(path).with_name(f"runtime-{runtime_digest}.bin").write_bytes(runtime)
                            sink.write(json.dumps({"runtime": runtime_digest,
                                                   "file": f"runtime-{runtime_digest}.bin"}) + "\n")
                    sink.write(json.dumps({"input": identity, "value": item}, ensure_ascii=True) + "\n")
                sink.write(json.dumps({"seen": identity, "test": test}) + "\n")
            return mechanic(context)

        return execute

    pr.materialize_package_mechanic = recording
    authority.materialize_package_mechanic = recording


import pytest  # noqa: E402 - the hook marker below


@pytest.hookimpl(hookwrapper=True, trylast=True)
def pytest_runtest_teardown(item, nextitem):  # noqa: ARG001 - pytest hook
    """Delete a finished test's `tmp_path` at once, so a long recording never fills the disk."""
    yield
    import shutil

    path = getattr(item, "funcargs", {}).get("tmp_path")
    if path is not None:
        shutil.rmtree(path, ignore_errors=True)


def record() -> tuple[list[dict], dict[str, str]]:
    """Run the tests in `SHARDS` processes and merge what they kept: the distinct inputs, each with
    its state inlined and the test files that reached it, and the small runtimes."""
    import shutil

    # The tests' own temporary folders grow fast (each SRD test keeps databases and packages), so
    # the work folder can be put on another drive (`RECORDING_WORK`), and each test's `tmp_path` is
    # deleted as soon as the test ends (`pytest_runtest_teardown` below).
    if "--from" in sys.argv:
        # Merge what another run recorded with this plugin (`shard-*.jsonl` in the folder).
        return merge(Path(sys.argv[sys.argv.index("--from") + 1]), remove=False)
    work = Path(os.environ.get("RECORDING_WORK", ROOT / ".mechanic-runs-recording"))
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir()
    # An empty shard would run pytest with no paths, that is, the whole suite.
    shards = [tests for tests in (RECORDED_TESTS[index::SHARDS] for index in range(SHARDS)) if tests]
    processes = []
    for index, tests in enumerate(shards):
        sink = work / f"shard-{index}.jsonl"
        environment = {**os.environ, RECORDING_ENV: str(sink), "PYTHONPATH": str(HERE)}
        plugins = ["-p", "generate_package_mechanic_runs"]
        if WITH_SPATIAL is not None:
            # The same test run also feeds sylvia-engine's spatial recording
            # (`generate_spatial_runs.py --from <dir>` merges it).
            engine_vectors = ROOT / "crates/sylvia-engine/tests/vectors"
            environment["PYTHONPATH"] = os.pathsep.join([str(HERE), str(engine_vectors)])
            environment["SYLVIA_SPATIAL_RUNS_RECORDING"] = str(WITH_SPATIAL / f"shard-{index}.jsonl")
            plugins += ["-p", "generate_spatial_runs"]
        log = open(work / f"shard-{index}.log", "w", encoding="utf-8")  # noqa: SIM115 - closed below
        processes.append((subprocess.Popen(
            [sys.executable, "-m", "pytest", "-q", *plugins,
             "-p", "no:cacheprovider", f"--basetemp={work / f'pytest-{index}'}", *tests],
            cwd=ROOT, env=environment, stdout=log, stderr=subprocess.STDOUT), log))
    for process, log in processes:
        process.wait()
        log.close()
    for index in range(len(shards)):
        tail = (work / f"shard-{index}.log").read_text(encoding="utf-8").strip().splitlines()[-1:]
        print(f"shard {index}: {tail[0] if tail else '(no output)'}", flush=True)
    return merge(work, remove=os.environ.get("KEEP_RECORDING_WORK") is None)


def merge(work: Path, remove: bool) -> tuple[list[dict], dict[str, str]]:
    """The distinct inputs the shards in `work` kept, each with its state inlined and the tests
    that reached it, and the small runtimes."""
    import shutil

    states: dict[str, object] = {}
    runtimes: dict[str, str] = {}
    inputs: dict[str, dict] = {}
    tests: dict[str, set[str]] = {}
    for sink in sorted(work.glob("shard-*.jsonl")):
        for line in sink.read_text(encoding="utf-8").splitlines():
            entry = json.loads(line)
            if "state" in entry:
                states[entry["state"]] = entry["value"]
            elif "runtime" in entry:
                if "hex" in entry:
                    runtimes[entry["runtime"]] = entry["hex"]
                elif entry["runtime"] not in runtimes:
                    runtimes[entry["runtime"]] = runtime_patch((work / entry["file"]).read_bytes())
            elif "input" in entry:
                inputs[entry["input"]] = entry["value"]
            else:
                tests.setdefault(entry["seen"], set()).add(entry["test"])
    merged = []
    for key in sorted(inputs):
        item = inputs[key]
        item["context"]["state"] = states[item["context"]["state"]["$state"]]
        merged.append({"identity": key, "tests": sorted(tests.get(key, ())), **item})
    if remove:
        shutil.rmtree(work, ignore_errors=True)
    print(f"{len(merged)} distinct inputs from {sum(len(v) for v in tests.values())} test reaches, "
          f"{len(runtimes)} small runtimes", flush=True)
    return merged, dict(sorted(runtimes.items()))


# ── Replay ──────────────────────────────────────────────────────────────────────────────────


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


def expand(value: object, shared: dict) -> object:
    if isinstance(value, dict) and set(value) == {"__shared__"}:
        return expand(shared[value["__shared__"]], shared)
    if isinstance(value, dict):
        return {key: expand(item, shared) for key, item in value.items()}
    if isinstance(value, list):
        return [expand(item, shared) for item in value]
    return value


INPUT_FIELDS = ("identity", "tests", "package_id", "package_version", "package_sha256", "declaration",
                "runtime_sha256", "context")


def replay(inputs: list[dict], runtimes: dict[str, str], skipped: dict[str, int] | None = None) -> None:
    """Run each input in a fresh mechanic, as `generate_package_mechanic_vectors` runs its cases."""
    import gzip

    sys.path.insert(0, str(HERE))
    import generate_package_mechanic_vectors as base

    base.install_patches()
    known = base.known_runtimes()
    # A patched runtime is rebuilt for the replay; the file keeps the patch.
    base.DOCUMENTS.update({digest: value if isinstance(value, str) else patched(value["patch"]).hex()
                           for digest, value in runtimes.items()})
    shared: dict = {}
    cases = []
    skipped = dict(skipped or {})
    for item in inputs:
        case = {key: item[key] for key in INPUT_FIELDS}
        runtime = known.get(case["runtime_sha256"])
        if runtime is None and case["runtime_sha256"] in runtimes:
            runtime = {"document": case["runtime_sha256"]}
        if runtime is None:
            for test in case["tests"]:
                skipped[test] = skipped.get(test, 0) + 1
            continue
        record = base.run({**case, "runtime": runtime})
        cases.append({**{key: intern(value, shared) if key in ("context", "declaration") else value
                         for key, value in case.items()},
                      "record": record})
    document = {"python": sys.version.split()[0], "runtimes": runtimes, "skipped": dict(sorted(skipped.items())),
                "shared": dict(sorted(shared.items())), "cases": cases}
    data = (json.dumps(document, ensure_ascii=True, separators=(",", ":"), allow_nan=False) + "\n").encode("ascii")
    with open(OUTPUT, "wb") as raw, gzip.GzipFile(fileobj=raw, mode="wb", mtime=0, filename="") as sink:
        sink.write(data)
    failed = sum(1 for case in cases if "failed" in case["record"] or "materialize" in case["record"])
    print(f"{len(cases)} cases ({failed} failed or refused), {sum(skipped.values())} skipped on a large runtime, "
          f"{len(shared)} shared values, "
          f"{len(data) // 1024} KiB -> {OUTPUT.name} ({OUTPUT.stat().st_size // 1024} KiB)")


def kept_inputs() -> tuple[list[dict], dict[str, str], dict[str, int]]:
    """The inputs of the committed file, so the default run needs no pytest."""
    import gzip

    document = json.loads(gzip.decompress(OUTPUT.read_bytes()))
    shared = document["shared"]
    return ([{key: expand(case[key], shared) for key in INPUT_FIELDS} for case in document["cases"]],
            document["runtimes"], document["skipped"])


def platform_overrides() -> None:
    """`--overrides`: replay the committed inputs on this platform and write, to
    `package_mechanic_runs.<platform>-overrides.json`, the records that differ from the committed
    ones (recorded on Windows). Geometry goes through the platform C library in Python as in Rust,
    so a few spatial outcomes differ by platform; the Rust test compares against these there."""
    import gzip

    sys.path.insert(0, str(HERE))
    import generate_package_mechanic_vectors as base

    base.install_patches()
    document = json.loads(gzip.decompress(OUTPUT.read_bytes()))
    shared, runtimes = document["shared"], document["runtimes"]
    known = base.known_runtimes()
    base.DOCUMENTS.update({digest: value if isinstance(value, str) else patched(value["patch"]).hex()
                           for digest, value in runtimes.items()})
    platform = "windows" if sys.platform == "win32" else "linux"
    overrides = {}
    for case in document["cases"]:
        item = {key: expand(case[key], shared) for key in INPUT_FIELDS}
        runtime = known.get(item["runtime_sha256"]) or {"document": item["runtime_sha256"]}
        record = base.run({**item, "runtime": runtime})
        if record != case["record"]:
            overrides[case["identity"]] = record
    path = HERE / f"package_mechanic_runs.{platform}-overrides.json"
    path.write_text(json.dumps({"python": sys.version.split()[0], "platform": platform, "records": overrides},
                               ensure_ascii=True, indent=1) + "\n", encoding="ascii")
    print(f"{len(overrides)} of {len(document['cases'])} records differ on {platform} -> {path.name}")


if __name__ == "__main__":
    if "--overrides" in sys.argv:
        platform_overrides()
    else:
        replay(*(record() if "--record" in sys.argv or "--from" in sys.argv else kept_inputs()))
