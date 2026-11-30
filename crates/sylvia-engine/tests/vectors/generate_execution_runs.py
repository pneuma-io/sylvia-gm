"""Record every `execute_tool` call Python's tests make directly, and what the frozen Python gives
for each, for sylvia-engine's `execution_runs` replay.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-engine/tests/vectors/generate_execution_runs.py --record
    .venv/Scripts/python.exe -I crates/sylvia-engine/tests/vectors/generate_execution_runs.py

(`.venv/bin/python` on Linux.) Reference tooling for the port, retired with the Python source.

`--record` runs the tests in `crates/sylvia-app/tests/vectors/package_mechanic_runs.tests.txt` under
pytest with this file as a plugin. Every top-level `execute_tool` call made from a test module
itself (not from a package mechanic: `package_mechanic_runs` has those) with an
`AuthorityMemoryStateBridge` is kept: the tools as their raw definitions, the bridge's namespace,
authority state and participants as they were on entry, the parameters, and a pending choice's
resolution. A call is kept only when it can be replayed as it ran: the raw definitions must load
back to the same tools, the combat state must be the bridge's own, there must be no execution
budget other than a fresh default one, no other extras and no procedure executor, and a tool that calls another needs the test's
nested executor. Every other call is counted per test (`skipped`), for the audit to read by hand.

The default run replays each kept call on its own through `generate_execution_vectors.run`
(fresh bridge, the standard nested executor, a fixed seed per case, `shuffle` keeping order) and
writes `execution_runs.json.gz` in the shape `exec_common::check_all` reads, each case labelled
with the tests that made it (`audit`). Large states are kept once, by name.
"""

from __future__ import annotations

import gzip
import hashlib
import json
import os
import subprocess
import sys
import threading
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
OUTPUT = HERE / "execution_runs.json.gz"
RECORDING_ENV = "SYLVIA_EXECUTION_RUNS_RECORDING"
SHARDS = int(os.environ.get("RECORDING_SHARDS", "6"))
TESTS_FILE = ROOT / "crates/sylvia-app/tests/vectors/package_mechanic_runs.tests.txt"
RECORDED_TESTS: list[str] = [
    "tests/" + line.split("\t")[1].strip()
    for line in TESTS_FILE.read_text(encoding="utf-8").splitlines()
    if line.strip() and not line.startswith("#")
]
PARAMETER_FIELDS = ("name", "type", "resolve", "required", "default", "enum_values", "description", "minimum",
                    "maximum", "items", "min_items", "max_items", "unique_items", "from_state")

os.environ.pop("SYLVIA_RUNTIME_CACHE_DIR", None)


def _digest(text: str) -> str:
    return hashlib.sha256(text.encode("ascii")).hexdigest()


# ── Recording (pytest plugin) ─────────────────────────────────────────────────────────────


def _raw_tool(tool) -> dict:
    """The raw definition `RulesetRuntime._parse_ruleset` builds `tool` from."""
    return {
        "description": tool.description,
        "parameters": [{name: getattr(parameter, name) for name in PARAMETER_FIELDS} for parameter in tool.parameters],
        "pre_conditions": tool.pre_conditions, "effects": tool.effects, "narrative": tool.narrative,
        "metadata": tool.metadata, "range": tool.range,
    }


def _request(request) -> dict:
    return {"choice_id": request.choice_id, "prompt": request.prompt,
            "options": [{"option_id": option.option_id, "label": option.label} for option in request.options]}


def _calls_another(tools: dict) -> bool:
    return '"call"' in json.dumps({name: tool.effects for name, tool in tools.items()}, default=str)


def pytest_configure(config):  # noqa: ARG001 - pytest hook
    """Wrap `execute_tool` wherever a loaded module holds it."""
    import copy
    import importlib
    import inspect
    import pkgutil

    import sylvia_gm
    import sylvia_gm.runtime._tool_executor as executor
    from sylvia_gm.application.package_runtime import AuthorityMemoryStateBridge
    from sylvia_gm.domain.authority import thaw_json_value
    from sylvia_gm.runtime._runtime import RulesetRuntime
    from sylvia_gm.runtime._types import ExecutionBudget

    for module in pkgutil.walk_packages(sylvia_gm.__path__, "sylvia_gm."):
        try:
            importlib.import_module(module.name)
        except Exception:  # noqa: BLE001,S112 - an optional module that cannot import is not wrapped
            continue
    path = os.environ[RECORDING_ENV]
    tests_root = str(ROOT / "tests")
    runtime_file = inspect.getsourcefile(RulesetRuntime)
    original = executor.execute_tool
    depth = threading.local()
    seen: set[str] = set()

    def plain(value):
        thawed = thaw_json_value(copy.deepcopy(value))
        json.dumps(thawed, allow_nan=False)
        return thawed

    def keep(arguments: dict) -> tuple[dict | None, str]:
        """The call as a replayable case, or the reason it is not one."""
        bridge = arguments["state_bridge"]
        if bridge is not None and type(bridge) is not AuthorityMemoryStateBridge:
            return None, "bridge"
        if bridge is not None and bridge._player_spatial_view:
            return None, "player spatial view"
        # `execute_tool` runs with `budget or ExecutionBudget()`: a fresh default budget is no budget,
        # and a fresh budget with other limits is kept by its limits.
        budget = arguments["budget"]
        limits = None
        if budget is not None and budget != ExecutionBudget():
            fresh = ExecutionBudget(budget.max_operations, budget.max_call_depth)
            if budget != fresh:
                return None, "budget"
            limits = [budget.max_operations, budget.max_call_depth]
        if arguments["procedure_executor"] is not None:
            return None, "procedures"
        extras = dict(arguments["extras"] or {})
        control = extras.pop("mechanics_choice_resolution", None)
        if extras:
            return None, "extras"
        combat = arguments["combat_state"]
        if bridge is not None and combat not in (None, {}) and combat is not bridge.combat_state                 and combat != bridge.combat_state:
            return None, "combat state"
        tools = arguments["tool_defs"]
        if arguments["tool_executor"] is None and _calls_another(tools):
            return None, "no nested executor"
        raw = {"tools": {name: _raw_tool(tool) for name, tool in tools.items()}}
        if arguments["ruleset_config"]:
            raw["features"] = arguments["ruleset_config"]
        if arguments["definitions"]:
            raw["definitions"] = arguments["definitions"]
        try:
            raw = plain(raw)
            if RulesetRuntime(None, copy.deepcopy(raw)).tools != dict(tools):
                return None, "tools do not reload"
            if bridge is None:
                # A direct call with no state bridge: its own combat dict, and no mutations to compare.
                case = {"document": raw, "tool": arguments["tool_name"], "params": plain(arguments["params"]),
                        "namespace": "pkg.test", "state_value": {}, "participants_value": {}, "no_bridge": True,
                        "combat": plain(combat or {})}
            else:
                namespace = bridge.namespace
                state = plain({f"{namespace}.state": bridge._state, f"{namespace}.entities": bridge._entities,
                               f"{namespace}.combat": bridge._combat})
                case = {"document": raw, "tool": arguments["tool_name"], "params": plain(arguments["params"]),
                        "namespace": namespace, "state_value": state,
                        "participants_value": plain(bridge._participants)}
            if limits is not None:
                case["budget"] = limits
            if control is not None:
                case["choice"] = {
                    "choice_id": control.choice_id, "option_id": control.option_id,
                    "expected_request": _request(control.expected_request),
                    "prior_answers": [[_request(request), option] for request, option in control.prior_answers]}
        except Exception:  # noqa: BLE001 - a value that is not JSON, or tools that do not load
            return None, "not JSON or does not load"
        return case, ""

    def recording(tool_name, params, tool_defs, state_bridge, ruleset_config, definitions, combat_state=None,
                  tool_executor=None, extras=None, procedure_executor=None, budget=None):
        level = getattr(depth, "level", 0)
        stack = inspect.stack(0)
        caller = stack[1].filename
        # `RulesetRuntime(...).execute_tool(...)` from a test: the test is one frame further out.
        if caller == runtime_file and len(stack) > 2:
            caller = stack[2].filename
        if level == 0 and caller.startswith(tests_root):
            test = os.environ.get("PYTEST_CURRENT_TEST", "").split(" ")[0]
            case, reason = keep(dict(tool_name=tool_name, params=params, tool_defs=tool_defs, state_bridge=state_bridge,
                                     ruleset_config=ruleset_config, definitions=definitions, combat_state=combat_state,
                                     tool_executor=tool_executor, extras=extras,
                                     procedure_executor=procedure_executor, budget=budget))
            with open(path, "a", encoding="utf-8") as sink:
                if case is None:
                    sink.write(json.dumps({"skipped": test, "reason": reason}) + "\n")
                else:
                    text = json.dumps(case, ensure_ascii=True, allow_nan=False)
                    identity = _digest(text)
                    if identity not in seen:
                        seen.add(identity)
                        sink.write(json.dumps({"call": identity, "value": case}, ensure_ascii=True) + "\n")
                    sink.write(json.dumps({"seen": identity, "test": test}) + "\n")
        depth.level = level + 1
        try:
            return original(tool_name, params, tool_defs, state_bridge, ruleset_config, definitions, combat_state,
                            tool_executor, extras, procedure_executor, budget)
        finally:
            depth.level = level

    recording.__wrapped__ = original
    for module in list(sys.modules.values()):
        if module is None or not getattr(module, "__name__", "").startswith("sylvia_gm"):
            continue
        for attribute, value in list(vars(module).items()):
            if value is original:
                setattr(module, attribute, recording)

    # A test's own `execute_effects(effects, context)` on a context holding only parameters and
    # variables (no bridge, entities, configuration, combat, budget or nested executor) is kept as
    # a one-tool case: its parameters are the tool's, typed by value, and its variables arrive
    # through an `audit_vars` object parameter that leading `set` effects copy into place.
    import sylvia_gm.runtime._effect_executor as effect_executor

    original_effects = effect_executor.execute_effects
    kinds = ((bool, "boolean"), (int, "integer"), (float, "number"), (str, "string"), (list, "array"),
             (dict, "object"))

    def effects_case(effects, context) -> tuple[dict | None, str]:
        if (context.state_bridge is not None or context.entities or context.ruleset_config
                or context.definitions or context.combat_state or context.procedure_executor is not None
                or context.extras or (context.budget is not None and context.budget != ExecutionBudget())):
            return None, "effects context"
        try:
            params, variables = plain(context.params), plain(context.vars)
            parameters = []
            for name, value in params.items():
                kind = next((label for cls, label in kinds if isinstance(value, cls)), None)
                if kind is None or not name.isidentifier() or name.startswith("_") or name == "audit_vars":
                    return None, "effects parameters"
                parameters.append({"name": name, "type": kind, "required": True})
            if any(not name.startswith("_") or not name.isidentifier() for name in variables):
                return None, "effects variables"
            leading = [{"set": {"field": name, "value": f"audit_vars.{name}"}} for name in variables]
            if variables:
                parameters.append({"name": "audit_vars", "type": "object", "required": True})
                params = {**params, "audit_vars": variables}
            raw = plain({"tools": {"main": {"parameters": parameters, "effects": leading + list(effects)}}})
            RulesetRuntime(None, copy.deepcopy(raw))
        except Exception:  # noqa: BLE001 - not JSON, or does not load
            return None, "effects not JSON or does not load"
        return {"document": raw, "tool": "main", "params": params, "namespace": "pkg.test", "state_value": {},
                "participants_value": {}, "no_bridge": True, "combat": {}}, ""

    def recording_effects(effects, context, tool_executor=None):
        if getattr(depth, "level", 0) == 0 and tool_executor is None \
                and inspect.stack(0)[1].filename.startswith(tests_root):
            test = os.environ.get("PYTEST_CURRENT_TEST", "").split(" ")[0]
            try:
                case, reason = effects_case(effects, context)
                with open(path, "a", encoding="utf-8") as sink:
                    if case is None:
                        sink.write(json.dumps({"skipped": test, "reason": reason}) + "\n")
                    else:
                        identity = _digest(json.dumps(case, ensure_ascii=True, allow_nan=False))
                        if identity not in seen:
                            seen.add(identity)
                            sink.write(json.dumps({"call": identity, "value": case}, ensure_ascii=True) + "\n")
                        sink.write(json.dumps({"seen": identity, "test": test}) + "\n")
            except Exception:  # noqa: BLE001,S110 - recording never changes what the test sees
                pass
        return original_effects(effects, context, tool_executor)

    recording_effects.__wrapped__ = original_effects
    for module in list(sys.modules.values()):
        if module is None or not getattr(module, "__name__", "").startswith("sylvia_gm"):
            continue
        for attribute, value in list(vars(module).items()):
            if value is original_effects:
                setattr(module, attribute, recording_effects)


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


def record() -> tuple[list[dict], dict[str, int]]:
    import shutil

    work = Path(os.environ.get("RECORDING_WORK", ROOT / ".execution-runs-recording"))
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    tests = [t for t in (os.environ.get("RECORDING_ONLY") or "").split(",") if t] or RECORDED_TESTS
    # An empty shard would run pytest with no paths, that is, the whole suite.
    shards = [chunk for chunk in (tests[index::SHARDS] for index in range(SHARDS)) if chunk]
    processes = []
    for index, chunk in enumerate(shards):
        environment = {**os.environ, RECORDING_ENV: str(work / f"shard-{index}.jsonl"), "PYTHONPATH": str(HERE)}
        log = open(work / f"shard-{index}.log", "w", encoding="utf-8")  # noqa: SIM115 - closed below
        processes.append((subprocess.Popen(
            [sys.executable, "-m", "pytest", "-q", "-p", "generate_execution_runs", "-p", "no:cacheprovider",
             f"--basetemp={work / f'pytest-{index}'}", *chunk],
            cwd=ROOT, env=environment, stdout=log, stderr=subprocess.STDOUT), log))
    for process, log in processes:
        process.wait()
        log.close()
    calls: dict[str, dict] = {}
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
            if "call" in entry:
                calls[entry["call"]] = entry["value"]
            elif "skipped" in entry:
                key = f"{entry['skipped']} ({entry['reason']})"
                skipped[key] = skipped.get(key, 0) + 1
            else:
                seen.setdefault(entry["seen"], set()).add(entry["test"])
    shutil.rmtree(work, ignore_errors=True)
    inputs = [{**calls[key], "audit": sorted(seen.get(key, ()))} for key in sorted(calls)]
    print(f"{len(inputs)} distinct calls, {sum(skipped.values())} skipped", flush=True)
    return inputs, skipped


def shuffled_vars(document: dict) -> list[str]:
    """Every variable a top-level `shuffle` stores, in any tool: `shuffle` keeps order here, and the
    Rust test compares those lists as multisets."""
    names = []
    for tool in document["tools"].values():
        for effect in tool.get("effects") or []:
            if isinstance(effect, dict) and "shuffle" in effect and isinstance(effect.get("store_as"), str):
                names.append(effect["store_as"])
    return names


def replay(inputs: list[dict], skipped: dict[str, int]) -> None:
    sys.path.insert(0, str(HERE))
    import generate_execution_vectors as base

    states: dict[str, dict] = {}
    participant_sets: dict[str, dict] = {}
    documents: dict[str, dict] = {}

    def named(table: dict, value: dict) -> str:
        key = _digest(json.dumps(value, ensure_ascii=True, separators=(",", ":")))[:16]
        table[key] = value
        return key

    cases = []
    for index, item in enumerate(inputs):
        case = {key: item[key] for key in ("audit", "document", "tool", "params", "namespace", "no_bridge", "combat",
                                           "budget") if key in item}
        if "choice" in item:
            case["choice"] = item["choice"]
        case["state"] = named(states, item["state_value"])
        case["participants"] = named(participant_sets, item["participants_value"])
        case["seed"] = index
        case.update(base.run(case["document"], case["tool"], case["params"], state=item["state_value"],
                             participants=item["participants_value"], seed=index, choice=case.get("choice"),
                             namespace=case["namespace"], no_bridge=case.get("no_bridge", False),
                             combat=case.get("combat"), budget=case.get("budget")))
        if shuffled_vars(case["document"]):
            case["shuffled"] = shuffled_vars(case["document"])
        # A tool document many calls share (an SRD Lite subset) is kept once, by name.
        case["document"] = named(documents, case["document"])
        if base.wide({key: case[key] for key in ("result", "mutations") if key in case}):
            case["wide_int"] = True
        cases.append(case)
    document = {"python": sys.version.split()[0], "namespace": base.NAMESPACE, "state": {}, "participants": {},
                "states": dict(sorted(states.items())), "participant_sets": dict(sorted(participant_sets.items())),
                "documents": dict(sorted(documents.items())),
                "skipped": dict(sorted(skipped.items())), "cases": cases}
    data = (json.dumps(document, ensure_ascii=True, separators=(",", ":"), allow_nan=False) + "\n").encode("ascii")
    with open(OUTPUT, "wb") as raw, gzip.GzipFile(fileobj=raw, mode="wb", mtime=0, filename="") as sink:
        sink.write(data)
    print(f"{len(cases)} cases, {sum(skipped.values())} skipped, {len(data) // 1024} KiB -> {OUTPUT.name} "
          f"({OUTPUT.stat().st_size // 1024} KiB)")


def kept_inputs() -> tuple[list[dict], dict[str, int]]:
    document = json.loads(gzip.decompress(OUTPUT.read_bytes()))
    inputs = []
    for case in document["cases"]:
        item = {key: case[key] for key in ("audit", "document", "tool", "params", "namespace", "no_bridge", "combat",
                                           "budget") if key in case}
        if "choice" in case:
            item["choice"] = case["choice"]
        item["document"] = document["documents"][case["document"]]
        item["state_value"] = document["states"][case["state"]]
        item["participants_value"] = document["participant_sets"][case["participants"]]
        inputs.append(item)
    return inputs, document["skipped"]


def added() -> tuple[list[dict], dict[str, int]]:
    """`--add`: record `RECORDING_ONLY` and merge it into the kept inputs. A file recorded again
    replaces what it reached before, so a call no longer reached by its test is dropped."""
    fresh, fresh_skipped = record()
    files = {test.split("::")[0] for item in fresh for test in item["audit"]}
    files |= {key.split("::")[0] for key in fresh_skipped}
    files |= {t for t in (os.environ.get("RECORDING_ONLY") or "").split(",") if t}
    old, old_skipped = kept_inputs()
    merged: dict[str, dict] = {}
    for item, is_fresh in [(item, False) for item in old] + [(item, True) for item in fresh]:
        tests = [test for test in item["audit"] if is_fresh or test.split("::")[0] not in files]
        if not tests:
            continue
        body = {key: value for key, value in item.items() if key != "audit"}
        identity = _digest(json.dumps(body, ensure_ascii=True, sort_keys=True, allow_nan=False))
        entry = merged.setdefault(identity, {**body, "audit": []})
        entry["audit"] = sorted(set(entry["audit"]) | set(tests))
    skipped = {key: value for key, value in old_skipped.items() if key.split("::")[0] not in files}
    skipped.update(fresh_skipped)
    inputs = [merged[key] for key in sorted(merged)]
    print(f"{len(inputs)} distinct calls after the merge, {sum(skipped.values())} skipped", flush=True)
    return inputs, skipped


if __name__ == "__main__":
    if "--add" in sys.argv:
        replay(*added())
    else:
        replay(*(record() if "--record" in sys.argv else kept_inputs()))
