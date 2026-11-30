"""Record every result card, activity label and shot cue Python's tests project themselves, and
what the frozen Python gives for each, for sylvia-app's `direct_projection_runs` replay.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-app/tests/vectors/generate_direct_projection_runs.py --record

(`.venv/bin/python` on Linux.) Reference tooling for the port, retired with the Python source.

`--record` runs `RECORDING_ONLY` (a comma list of test files) under pytest with this file as a
plugin. A call a test makes itself (its caller is under `tests/`) of `project_result_card` or
`project_activity_label`, of the admission checks `validate_result_card_declaration` and
`validate_activity_label`, of `project_shot_effect`, or of package admission
(`validate_package_runtime`), is kept with the test that made it, once per distinct input. An
admitted runtime is kept by reference when it is a shipped one (SRD Lite, Riichi Mahjong, the
signal-and-static fixture), in the file's `documents` table up to 2 MiB, and counted in
`skipped` otherwise. The
projections a package mechanic makes are not kept here: its whole outcome, card and label
included, is replayed by `package_mechanic_runs`. Each kept input is then projected again and
written to `direct_projection_runs.json.gz` with Python's answer.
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
OUTPUT = HERE / "direct_projection_runs.json.gz"
RECORDING_ENV = "SYLVIA_DIRECT_PROJECTION_RECORDING"
SHARDS = int(os.environ.get("RECORDING_SHARDS", "4"))


def _plain(value):
    from sylvia_gm.domain.authority import thaw_json_value

    thawed = thaw_json_value(value)
    json.dumps(thawed, allow_nan=False)
    return thawed


def pytest_configure(config):  # noqa: ARG001 - pytest hook
    """Wrap the two projections wherever a loaded module holds them."""
    import importlib
    import pkgutil

    import sylvia_gm
    import sylvia_gm.application.result_card_admission as admission
    import generate_package_mechanic_vectors as mechanic

    import sylvia_gm.application.package_runtime as package_runtime
    import sylvia_gm.application.result_cards as cards
    import sylvia_gm.application.shot_effects as shots

    for module in pkgutil.walk_packages(sylvia_gm.__path__, "sylvia_gm."):
        try:
            importlib.import_module(module.name)
        except Exception:  # noqa: BLE001,S112 - an optional module that cannot import is not wrapped
            continue
    path = os.environ[RECORDING_ENV]
    tests_root = str(ROOT / "tests")
    seen: set[str] = set()
    known = mechanic.known_runtimes()

    def note(kind, **fields) -> None:
        try:
            if not inspect.stack(0)[2].filename.startswith(tests_root):
                return
            test = os.environ.get("PYTEST_CURRENT_TEST", "").split(" ")[0]
            item = {"kind": kind}
            for key, value in fields.items():
                if key == "runtime_bytes":
                    data = bytes(value)
                    digest = hashlib.sha256(data).hexdigest()
                    if digest in known:
                        item["runtime"] = known[digest]
                    elif len(data) <= 2 * 1024 * 1024:
                        item["runtime_hex"] = data.hex()
                    else:
                        raise ValueError("an unknown runtime over 2 MiB")
                    continue
                if key == "declarations":
                    item[key] = [mechanic.declaration_json(declaration) for declaration in value]
                    continue
                try:
                    item[key] = _plain(value)
                except (TypeError, ValueError):
                    if key != "public_context":
                        raise
                    # A test's raw execution context (dice results as objects): converted as the
                    # mechanic converts it before projecting (`_json_safe(result_payload)["context"]`).
                    from sylvia_gm.application.package_runtime import _json_safe

                    item[key] = _plain(_json_safe(value))
                    item["converted"] = True
            text = json.dumps(item, ensure_ascii=True, allow_nan=False)
            identity = hashlib.sha256(text.encode()).hexdigest()
            with open(path, "a", encoding="utf-8") as sink:
                if identity not in seen:
                    seen.add(identity)
                    sink.write(json.dumps({"input": identity, "value": item}, ensure_ascii=True) + "\n")
                sink.write(json.dumps({"seen": identity, "test": test}) + "\n")
        except Exception:  # noqa: BLE001,S110 - recording never changes what the test sees
            with open(path, "a", encoding="utf-8") as sink:
                sink.write(json.dumps({"skipped": os.environ.get("PYTEST_CURRENT_TEST", "").split(" ")[0]}) + "\n")

    def wrap(kind, original):
        if kind in ("card", "label"):
            def recording(declaration, *, parameters, public_context):
                note(kind, declaration=declaration, parameters=parameters, public_context=public_context)
                return original(declaration, parameters=parameters, public_context=public_context)
        elif kind == "admission":
            def recording(*, package_id, declarations, runtime_bytes):
                note(kind, package_id=package_id, declarations=declarations, runtime_bytes=runtime_bytes)
                return original(package_id=package_id, declarations=declarations, runtime_bytes=runtime_bytes)
        elif kind == "shot":
            def recording(request, *, scene):
                note(kind, request=request, scene=scene)
                return original(request, scene=scene)
        elif kind == "validate_card":
            def recording(value, *, path="$.result_card", tool_names=None):
                note(kind, value=value, path=path, tool_names=None if tool_names is None else sorted(tool_names))
                return original(value, path=path, tool_names=tool_names)
        else:
            def recording(value, *, path):
                note(kind, value=value, path=path)
                return original(value, path=path)

        recording.__wrapped__ = original
        return recording

    for kind, owner, name in (("card", cards, "project_result_card"), ("label", cards, "project_activity_label"),
                              ("validate_card", admission, "validate_result_card_declaration"),
                              ("validate_label", admission, "validate_activity_label"),
                              ("shot", shots, "project_shot_effect"),
                              ("admission", package_runtime, "validate_package_runtime")):
        original = getattr(owner, name)
        wrapped = wrap(kind, original)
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


def record() -> tuple[list[dict], dict[str, int]]:
    import shutil

    work = Path(os.environ.get("RECORDING_WORK", ROOT / ".direct-projection-recording"))
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    tests = [t for t in (os.environ.get("RECORDING_ONLY") or "").split(",") if t]
    shards = [chunk for chunk in (tests[index::SHARDS] for index in range(SHARDS)) if chunk]
    processes = []
    for index, chunk in enumerate(shards):
        environment = {**os.environ, RECORDING_ENV: str(work / f"shard-{index}.jsonl"), "PYTHONPATH": str(HERE)}
        log = open(work / f"shard-{index}.log", "w", encoding="utf-8")  # noqa: SIM115 - closed below
        processes.append((subprocess.Popen(
            [sys.executable, "-m", "pytest", "-q", "-p", "generate_direct_projection_runs", "-p", "no:cacheprovider",
             f"--basetemp={work / f'pytest-{index}'}", *chunk],
            cwd=ROOT, env=environment, stdout=log, stderr=subprocess.STDOUT), log))
    for process, log in processes:
        process.wait()
        log.close()
    inputs: dict[str, dict] = {}
    seen: dict[str, set[str]] = {}
    skipped: dict[str, int] = {}
    for index in range(len(shards)):
        tail = (work / f"shard-{index}.log").read_text(encoding="utf-8").strip().splitlines()[-1:]
        print(f"shard {index}: {tail[0] if tail else '(no output)'}", flush=True)
        sink = work / f"shard-{index}.jsonl"
        if not sink.exists():
            continue
        for line in sink.read_text(encoding="utf-8").splitlines():
            entry = json.loads(line)
            if "input" in entry:
                inputs[entry["input"]] = entry["value"]
            elif "skipped" in entry:
                skipped[entry["skipped"]] = skipped.get(entry["skipped"], 0) + 1
            else:
                seen.setdefault(entry["seen"], set()).add(entry["test"])
    shutil.rmtree(work, ignore_errors=True)
    kept = [{**inputs[key], "tests": sorted(seen.get(key, ()))} for key in sorted(inputs)]
    print(f"{len(kept)} distinct projections, {sum(skipped.values())} skipped", flush=True)
    return kept, skipped


def package_outcome(package_id: str, declarations: tuple, data: bytes) -> dict:
    """As `generate_package_runtime_vectors.outcome`: the admission's result or its refusal."""
    import sylvia_gm.application.package_runtime as pr

    pr._clear_runtime_cache()
    try:
        pr.validate_package_runtime(package_id=package_id, declarations=declarations, runtime_bytes=data)
    except pr.PackageRuntimeError as error:
        return {"raise": "PackageRuntimeError", "message": str(error),
                "diagnostics": [item.as_payload() for item in error.diagnostics]}
    except Exception as error:  # noqa: BLE001 - every exception class is behaviour here
        return {"raise": type(error).__name__, "message": str(error), "diagnostics": []}
    return {"ok": True}


def replay(inputs: list[dict], skipped: dict[str, int]) -> None:
    sys.path.insert(0, str(HERE))
    import generate_package_mechanic_vectors as mechanic

    from sylvia_gm.application.result_card_admission import validate_activity_label, validate_result_card_declaration
    from sylvia_gm.application.result_cards import project_activity_label, project_result_card
    from sylvia_gm.application.shot_effects import project_shot_effect
    from sylvia_gm.domain.content_validation import ContentShapeError

    cases = []
    for item in inputs:
        if item["kind"] == "admission":
            data = (bytes.fromhex(item["runtime_hex"]) if "runtime_hex" in item
                    else mechanic.runtime_bytes(item["runtime"]))
            result = package_outcome(item["package_id"],
                                     tuple(mechanic.declaration_of(value) for value in item["declarations"]), data)
        elif item["kind"] == "shot":
            result = _plain(project_shot_effect(item["request"], scene=item["scene"]))
        elif item["kind"] in ("card", "label"):
            project = project_result_card if item["kind"] == "card" else project_activity_label
            result = _plain(project(item["declaration"], parameters=item["parameters"],
                                    public_context=item["public_context"]))
        else:
            try:
                if item["kind"] == "validate_card":
                    validate_result_card_declaration(item["value"], path=item["path"], tool_names=item["tool_names"])
                else:
                    validate_activity_label(item["value"], path=item["path"])
                result = {"ok": True}
            except ContentShapeError as error:
                result = {"diagnostics": [diagnostic.as_payload() for diagnostic in error.diagnostics]}
        cases.append({**item, "result": result})
    document = {"python": sys.version.split()[0], "skipped": dict(sorted(skipped.items())), "cases": cases}
    data = (json.dumps(document, ensure_ascii=True, separators=(",", ":"), allow_nan=False) + "\n").encode("ascii")
    with open(OUTPUT, "wb") as raw, gzip.GzipFile(fileobj=raw, mode="wb", mtime=0, filename="") as sink:
        sink.write(data)
    print(f"{len(cases)} cases, {sum(skipped.values())} skipped -> {OUTPUT.name} ({OUTPUT.stat().st_size // 1024} KiB)")


if __name__ == "__main__":
    if "--record" in sys.argv:
        replay(*record())
    else:
        document = json.loads(gzip.decompress(OUTPUT.read_bytes()))
        replay([{key: value for key, value in case.items() if key != "result"} for case in document["cases"]],
               document["skipped"])
