"""`project_preflight_path` cases from `tests/test_srd_movement_preview_route.py` (lane 1 test
audit, P10; `docs/rust-port/test-audit/lane-1.md`).

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-app/tests/vectors/generate_audit_preflight_path_vectors.py

Each case is a route, a cost and a scene, with Python's answer: the drawing, or the exception's
class and message. The cases are the tests' own: a route at the 1,024-point bound with private
fields beside the drawing ones (only the drawing's closed fields come back), 1,025 points, a
non-finite point, a point outside the map bounds, a truncated or unfound route, and invalid costs
(a bool, a negative, non-finite). JSON cannot hold a non-finite number, so one is written as
`{"$float": "nan"}` (or `"inf"`). Reference tooling only.
"""

from __future__ import annotations

import json
import math
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "src"))

from sylvia_gm.application.spatial_preview import project_preflight_path  # noqa: E402
from sylvia_gm.domain.authority import thaw_json_value  # noqa: E402

OUTPUT = Path(__file__).with_name("audit_preflight_path_vectors.json")


def portable(value):
    if isinstance(value, float) and not math.isfinite(value):
        return {"$float": "nan" if math.isnan(value) else ("inf" if value > 0 else "-inf")}
    if isinstance(value, dict):
        return {key: portable(item) for key, item in value.items()}
    if isinstance(value, list):
        return [portable(item) for item in value]
    return value


def main() -> None:
    cases = []
    bounded = {"map": {"id": "map", "revision": 0, "bounds": {"min": [-100] * 3, "max": [100] * 3}}}
    for change in ({}, {"points": [[0, 0, 0]] * 1025}, {"points": [[0, 0, 0], [float("nan"), 0, 0]]},
                   {"points": [[0, 0, 0], [101, 0, 0]]}, {"truncated": True}, {"found": False}):
        cases.append(({"points": [[0, 0, 0], [15, 0, 0]], "found": True, "truncated": False, **change}, 15, bounded))
    scene = {"map": {"id": "map", "revision": 4, "bounds": {"min": [-100] * 3, "max": [100] * 3}}}
    route = {"points": [[0, 0, 0]] * 1023 + [[15, 0, 1]], "found": True, "truncated": False,
             "snapshot_id": "private-hash", "metadata": {"secret": "not a drawing"}}
    for cost in (18.7, 0, True, -1, float("nan"), float("inf")):
        cases.append((route, cost, scene))
    records = []
    for route, cost, scene in cases:
        try:
            outcome = ["ok", thaw_json_value(project_preflight_path(route, cost, scene))]
        except Exception as error:  # every class is behaviour
            outcome = [type(error).__name__, str(error)]
        records.append({"route": portable(route), "cost": portable(cost), "scene": scene, "outcome": outcome})
    assert [record["outcome"][0] for record in records] == (
        ["ok"] + ["ValueError"] * 5 + ["ok", "ok"] + ["ValueError"] * 4), [r["outcome"][:1] for r in records]
    drawing = records[6]["outcome"][1]
    assert set(drawing) == {"notice", "map_id", "map_revision", "path"}
    assert set(drawing["path"]) == {"points", "found", "truncated", "cost"}
    OUTPUT.write_text(json.dumps({"python": sys.version.split()[0], "cases": records}, ensure_ascii=True,
                                 separators=(",", ":"), allow_nan=False) + "\n", encoding="utf-8", newline="\n")
    print(len(records), "cases")


if __name__ == "__main__":
    main()
