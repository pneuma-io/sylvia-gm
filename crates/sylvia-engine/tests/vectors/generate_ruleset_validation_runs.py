"""Record every Ruleset document Python's tests hand the validators, and what the frozen Python
gives for each, for sylvia-engine's `ruleset_validation_runs` replay.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-engine/tests/vectors/generate_ruleset_validation_runs.py --record
    .venv/Scripts/python.exe -I crates/sylvia-engine/tests/vectors/generate_ruleset_validation_runs.py --from <dir>

(`.venv/bin/python` on Linux.) Reference tooling for the port, retired with the Python source.

`--record` runs the lane 2 test audit's files (`../../../sylvia-app/tests/vectors/
package_mechanic_runs.tests.txt`, or `RECORDING_ONLY`, a comma list) under pytest with this file
as a plugin. A call a test makes itself (its caller is under `tests/`) of `validate_ruleset(text)`,
`validate_ruleset_data(data)` or `runtime_authoring_shape_errors(data)` is kept with the test that
made it; a document is kept once however many tests reach it. A document given as data is kept
as `CSafeDumper` YAML when that loads back to the same data, and counted in `skipped` otherwise.
`--from <dir>` merges the `shard-*.jsonl` files another run left in <dir>.

Each kept document is then recorded through `generate_ruleset_validation_vectors.record`, with that
generator's fixed orders, and written to `ruleset_validation_runs.json.gz` with the tests that
reached it.
"""

from __future__ import annotations

import gzip
import hashlib
import inspect
import json
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
OUTPUT = HERE / "ruleset_validation_runs.json.gz"
RECORDING_ENV = "SYLVIA_VALIDATION_RUNS_RECORDING"
SHARDS = int(os.environ.get("RECORDING_SHARDS", "6"))
TEST_LIST = ROOT / "crates/sylvia-app/tests/vectors/package_mechanic_runs.tests.txt"


def _digest(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


# ── Recording (pytest plugin) ─────────────────────────────────────────────────────────────


def pytest_configure(config):  # noqa: ARG001 - pytest hook
    """Wrap the three validators wherever a loaded module holds them."""
    import importlib
    import pkgutil

    import yaml

    import sylvia_gm
    import sylvia_gm.runtime._authoring_shape as shape
    import sylvia_gm.runtime._schema_validator as sv

    for module in pkgutil.walk_packages(sylvia_gm.__path__, "sylvia_gm."):
        try:
            importlib.import_module(module.name)
        except Exception:  # noqa: BLE001,S112 - an optional module that cannot import is not wrapped
            continue
    path = os.environ[RECORDING_ENV]
    tests_root = str(ROOT / "tests")
    seen: set[str] = set()

    def keep(value) -> tuple[str | None, str]:
        if isinstance(value, str):
            return value, ""
        try:
            text = yaml.dump(value, Dumper=yaml.CSafeDumper, sort_keys=False, allow_unicode=True)
            if yaml.load(text, Loader=yaml.CSafeLoader) != value:
                return None, "data does not round-trip"
        except Exception:  # noqa: BLE001 - data YAML cannot hold
            return None, "data is not YAML"
        return text, ""

    def note(value) -> None:
        try:
            if not inspect.stack(0)[2].filename.startswith(tests_root):
                return
            test = os.environ.get("PYTEST_CURRENT_TEST", "").split(" ")[0]
            text, reason = keep(value)
            with open(path, "a", encoding="utf-8") as sink:
                if text is None:
                    sink.write(json.dumps({"skipped": test, "reason": reason}) + "\n")
                    return
                identity = _digest(text)
                if identity not in seen:
                    seen.add(identity)
                    sink.write(json.dumps({"text": identity, "value": text}, ensure_ascii=True) + "\n")
                sink.write(json.dumps({"seen": identity, "test": test}) + "\n")
        except Exception:  # noqa: BLE001,S110 - recording never changes what the test sees
            pass

    def wrap(original):
        def recording(*args, **kwargs):
            note(args[0] if args else next(iter(kwargs.values()), None))
            return original(*args, **kwargs)

        recording.__wrapped__ = original
        return recording

    for owner, name in ((sv, "validate_ruleset"), (sv, "validate_ruleset_data"),
                        (shape, "runtime_authoring_shape_errors")):
        original = getattr(owner, name)
        wrapped = wrap(original)
        for module in list(sys.modules.values()):
            if module is None or not getattr(module, "__name__", "").startswith("sylvia_gm"):
                continue
            for attribute, value in list(vars(module).items()):
                if value is original:
                    setattr(module, attribute, wrapped)


import pytest  # noqa: E402 - the hook marker below


@pytest.hookimpl(hookwrapper=True, trylast=True)
def pytest_runtest_teardown(item, nextitem):  # noqa: ARG001 - pytest hook
    """Delete a finished test's `tmp_path` at once, so a long recording never fills the disk."""
    yield
    import shutil

    path = getattr(item, "funcargs", {}).get("tmp_path")
    if path is not None:
        shutil.rmtree(path, ignore_errors=True)


# ── Recording run and replay ──────────────────────────────────────────────────────────────


def merge(work: Path) -> tuple[list[dict], dict[str, int]]:
    texts: dict[str, str] = {}
    seen: dict[str, set[str]] = {}
    skipped: dict[str, int] = {}
    for sink in sorted(work.glob("shard-*.jsonl")):
        for line in sink.read_text(encoding="utf-8").splitlines():
            entry = json.loads(line)
            if "text" in entry:
                texts[entry["text"]] = entry["value"]
            elif "skipped" in entry:
                key = f"{entry['skipped']} ({entry['reason']})"
                skipped[key] = skipped.get(key, 0) + 1
            else:
                seen.setdefault(entry["seen"], set()).add(entry["test"])
    inputs = [{"text": texts[key], "tests": sorted(seen.get(key, ()))} for key in sorted(texts)]
    print(f"{len(inputs)} distinct documents, {sum(skipped.values())} skipped", flush=True)
    return inputs, skipped


def record() -> tuple[list[dict], dict[str, int]]:
    import shutil

    work = Path(os.environ.get("RECORDING_WORK", ROOT / ".validation-runs-recording"))
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    listed = ["tests/" + line.split("\t")[1].strip()
              for line in TEST_LIST.read_text(encoding="utf-8").splitlines() if line.strip() and not line.startswith("#")]
    tests = [t for t in (os.environ.get("RECORDING_ONLY") or "").split(",") if t] or listed
    # An empty shard would run pytest with no paths, that is, the whole suite.
    shards = [chunk for chunk in (tests[index::SHARDS] for index in range(SHARDS)) if chunk]
    processes = []
    for index, chunk in enumerate(shards):
        environment = {**os.environ, RECORDING_ENV: str(work / f"shard-{index}.jsonl"), "PYTHONPATH": str(HERE)}
        log = open(work / f"shard-{index}.log", "w", encoding="utf-8")  # noqa: SIM115 - closed below
        processes.append((subprocess.Popen(
            [sys.executable, "-m", "pytest", "-q", "-p", "generate_ruleset_validation_runs", "-p", "no:cacheprovider",
             f"--basetemp={work / f'pytest-{index}'}", *chunk],
            cwd=ROOT, env=environment, stdout=log, stderr=subprocess.STDOUT), log))
    for process, log in processes:
        process.wait()
        log.close()
    for index in range(len(shards)):
        tail = (work / f"shard-{index}.log").read_text(encoding="utf-8").strip().splitlines()[-1:]
        print(f"shard {index}: {tail[0] if tail else '(no output)'}", flush=True)
    result = merge(work)
    shutil.rmtree(work, ignore_errors=True)
    return result


def replay(inputs: list[dict], skipped: dict[str, int]) -> None:
    sys.path.insert(0, str(HERE))
    import generate_ruleset_validation_vectors as base

    cases = [{"text": item["text"], "tests": item["tests"], **base.record(item["text"])} for item in inputs]
    document = {"python": sys.version.split()[0], "skipped": dict(sorted(skipped.items())), "cases": cases}
    data = (json.dumps(document, ensure_ascii=True, separators=(",", ":"), allow_nan=False) + "\n").encode("ascii")
    with open(OUTPUT, "wb") as raw, gzip.GzipFile(fileobj=raw, mode="wb", mtime=0, filename="") as sink:
        sink.write(data)
    print(f"{len(cases)} cases, {sum(skipped.values())} skipped, {len(data) // 1024} KiB -> {OUTPUT.name} "
          f"({OUTPUT.stat().st_size // 1024} KiB)")


if __name__ == "__main__":
    if "--from" in sys.argv:
        replay(*merge(Path(sys.argv[sys.argv.index("--from") + 1])))
    elif "--record" in sys.argv:
        replay(*record())
    else:
        document = json.loads(gzip.decompress(OUTPUT.read_bytes()))
        replay([{"text": case["text"], "tests": case["tests"]} for case in document["cases"]], document["skipped"])
