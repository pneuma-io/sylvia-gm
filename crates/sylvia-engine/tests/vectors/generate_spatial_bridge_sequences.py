"""Generate spatial bridge sequences for sylvia-engine's `spatial_bridge_sequences` test from the frozen
Python reference.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-engine/tests/vectors/generate_spatial_bridge_sequences.py

(`.venv/bin/python` on Linux.) Reference tooling for the port, retired with the Python source.

The test audit's answer to the evidence tests in `tests/test_spatial_runtime.py` (repeated reads,
the evidence limit, snapshot references, circle-overlap reuse): each sequence runs the test's own
steps on an `AuthorityMemoryStateBridge` and records, after every step, its answer (or the
exception's class and message) and how many evidence entries the bridge holds. A step's snapshot
may name an earlier step's answer (`{"step": k}`). The Rust test runs the same steps on
`MemoryStateBridge` and must agree on every answer and count. A caller changing a returned answer
is not replayed: Rust answers are owned values.
"""

from __future__ import annotations

import copy
import gzip
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
OUTPUT = HERE / "spatial_bridge_sequences.json.gz"
sys.path.insert(0, str(ROOT))

from sylvia_gm.application.package_runtime import AuthorityMemoryStateBridge  # noqa: E402
from sylvia_gm.domain.authority import thaw_json_value  # noqa: E402
from tests.srd_creature_space_fixtures import NS, state as space_state  # noqa: E402
from tests.test_spatial_runtime import _PACKAGE_ID, _query, _scene  # noqa: E402


def run(namespace: str, values: dict, steps: list[dict]) -> list[dict]:
    bridge = AuthorityMemoryStateBridge(namespace, copy.deepcopy(values))
    answers: list[object] = []
    records = []
    for step in steps:
        try:
            if step["op"] == "query":
                snapshot = step.get("snapshot")
                if isinstance(snapshot, dict) and "step" in snapshot:
                    snapshot = answers[snapshot["step"]]
                answer = bridge.spatial_query(step["scene"], operation=step["operation"],
                                              query=copy.deepcopy(step["query"]), snapshot=snapshot)
            elif step["op"] == "snapshot":
                answer = bridge.spatial_snapshot(step["scene"])
            else:
                bridge.write_field("state", step["field"], copy.deepcopy(step["value"]))
                answer = None
            record = {"answer": thaw_json_value(copy.deepcopy(answer))}
        except Exception as error:  # noqa: BLE001 - every exception class is behaviour here
            answer = None
            record = {"raise": [type(error).__name__, str(error)]}
        answers.append(answer)
        record["evidence"] = len(bridge.spatial_evidence)
        records.append(record)
    return records


def sequences() -> list[dict]:
    out = []
    ray = {"op": "query", "scene": "state.scene", "operation": "ray", "query": _query("ray")}
    base = {f"{_PACKAGE_ID}.state": {"scene": _scene()}}
    changed = {"op": "write", "field": "scene", "value": _scene(revision=1, active=False)}
    out.append({"name": "test_repeated_spatial_reads_share_evidence_without_mutable_aliases",
                "namespace": _PACKAGE_ID, "values": base, "steps": [ray] * 131 + [changed, ray]})
    distinct = [ray | {"query": _query("ray") | {"destination": [10, 3 + i / 1000, 1]}} for i in range(128)]
    out.append({"name": "test_distinct_spatial_queries_still_enforce_the_evidence_limit",
                "namespace": _PACKAGE_ID, "values": base,
                "steps": distinct + [ray | {"query": _query("ray") | {"destination": [10, 4, 1]}}]})
    snapshot = {"op": "snapshot", "scene": "state.scene"}
    out.append({"name": "test_repeated_snapshot_references_share_evidence_but_changed_scenes_do_not",
                "namespace": _PACKAGE_ID, "values": base,
                "steps": [snapshot] * 131 + [changed, snapshot, ray | {"snapshot": {"step": 0}}]})

    values = space_state(position=(7.5, 0, 0))
    scene = copy.deepcopy(values[NS + ".state"]["spatial_scene"])
    query = {"map_id": "space", "moving_entity_id": "hero", "fixed_entity_id": "guard",
             "origin": [0, 0, 0], "destination": [15, 0, 0], "moving_radius": 2.5, "fixed_radius": 2.5}
    overlap = {"op": "query", "scene": "state.spatial_scene", "operation": "circle_overlap", "query": query}
    steps = [overlap]
    scene["map"]["revision"] += 1
    scene["entities"][0]["position"] = [2, 1, 0]
    steps += [{"op": "write", "field": "spatial_scene", "value": copy.deepcopy(scene)}, overlap, overlap]
    for identity, field, value in (("hero", "height", 5), ("guard", "height", 5), ("guard", "position", [50, 0, 0])):
        scene["map"]["revision"] += 1
        next(row for row in scene["entities"] if row["id"] == identity)[field] = value
        steps += [{"op": "write", "field": "spatial_scene", "value": copy.deepcopy(scene)}, overlap]
    out.append({"name": "test_explicit_circle_overlap_reuses_proven_facts_and_invalidates_changed_bodies",
                "namespace": NS, "values": values, "steps": steps})

    values = space_state(position=(7.5, 0, 0))
    scene = copy.deepcopy(values[NS + ".state"]["spatial_scene"])
    query = {"map_id": "space", "moving_entity_id": "hero", "fixed_entity_id": "guard",
             "destination": [15, 0, 0], "moving_radius": 2.5, "fixed_radius": 2.5}
    overlap = {"op": "query", "scene": "state.spatial_scene", "operation": "circle_overlap", "query": query}
    explicit = overlap | {"query": query | {"origin": [0, 0, 0]}}
    steps = [{"op": "snapshot", "scene": "state.spatial_scene"}, overlap]
    scene["map"]["revision"] += 1
    scene["entities"][0]["position"] = [0, 20, 0]
    steps += [{"op": "write", "field": "spatial_scene", "value": copy.deepcopy(scene)}, overlap, explicit,
              explicit | {"snapshot": {"step": 0}}]
    scene["map"]["revision"] += 1
    scene["entities"][1]["active"] = False
    steps += [{"op": "write", "field": "spatial_scene", "value": copy.deepcopy(scene)}, explicit]
    out.append({"name": "test_circle_overlap_reuse_keeps_default_origins_and_snapshot_requests_exact",
                "namespace": NS, "values": values, "steps": steps})
    return out


def main() -> int:
    cases = []
    for sequence in sequences():
        sequence["values"] = thaw_json_value(sequence["values"])
        sequence["records"] = run(sequence["namespace"], sequence["values"], sequence["steps"])
        cases.append(sequence)
    data = (json.dumps({"python": sys.version.split()[0], "cases": cases}, ensure_ascii=True, allow_nan=False,
                       separators=(",", ":")) + "\n").encode("ascii")
    # Gzipped: the repeated steps repeat their answers.
    with open(OUTPUT, "wb") as raw, gzip.GzipFile(fileobj=raw, mode="wb", mtime=0, filename="") as sink:
        sink.write(data)
    for case in cases:
        last = case["records"][-1]
        print(case["name"][:60], len(case["steps"]), "steps; last:", json.dumps(last)[:120])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
