"""TD native panel controls through Python's owner (lane 1 test audit, P9;
`docs/rust-port/test-audit/lane-1.md`), beside `generate_panel_action_runs.py`, whose `scenario`,
`plain` and step format this reuses (pointed at its own folder); its own scenarios and files stay as
they are.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_audit_td_native_panel_runs.py

`tests/test_td_native_panel_repairs.py` runs `scripts/qa/verify_td_native_panels.py` and
`verify_td_authored_cover.py` in a subprocess, so their owner calls were never recorded. These
scenarios make the same calls on the public, cleaned fixture `tests/fixtures/td-native-panels-0.1.6`
(its own conformance scenario and character), each on its own base:

- `controls`: the character panel's crouch, stand and reload-retain controls, each previewed,
  executed with its confirmation and retried exactly, then an enemy selected through the panel
  refused ("not currently controlled");
- `cover-<orientation>-<angle>`: the QA script's authored low edges, a vertical quarter edge
  against a prone target and a horizontal half edge against a crouched one, each shot from the
  protected and the open side: the map's fire control previewed, then executed with its
  confirmation.

Each step records its answer or failure; `final.sqlite3.gz` is each database afterwards.
`tests/audit_td_native_panels.rs` replays them. Reference tooling only.
"""

from __future__ import annotations

import io
import json
import math
import sys
import zipfile
from copy import deepcopy
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path[:0] = [str(ROOT / "src"), str(ROOT), str(HERE)]

import generate_panel_action_runs as panel  # noqa: E402
from sylvia_gm.application.authority import AuthorityOwner, CampaignCreate  # noqa: E402
from sylvia_gm.domain.authority import (  # noqa: E402
    Participant,
    ParticipantValidationStatus,
    StateValue,
    WriterRole,
    thaw_json_value,
)

panel.OUT = HERE / "audit_td_native_panels"
OUT = panel.OUT
FIXTURE = ROOT / "tests/fixtures/td-native-panels-0.1.6.sylvia-gm-package"
ARCHIVE = FIXTURE.read_bytes()
with zipfile.ZipFile(io.BytesIO(ARCHIVE)) as package:
    PRIMARY = next(row for row in json.loads(package.read("manifest.json"))["packages"]
                   if row["participant_artifacts"])
    NS = PRIMARY["id"]
    SCENE = json.loads(package.read(f"packages/{NS}/conformance/panel-edge-combat.json"))
    CHARACTER = json.loads(package.read(f"packages/{NS}/conformance/character.json"))
ARTIFACT = PRIMARY["participant_artifacts"][0]
HEIGHTS = {"STANDING": 1.8, "CROUCHED": 1.15, "PRONE": 0.45}


def create(owner: AuthorityOwner, campaign: str, initial_state: dict) -> None:
    candidate = owner.install_package_archive(io.BytesIO(ARCHIVE), install_id="fixture-package")
    owner.create_campaign(CampaignCreate(
        campaign_id=campaign, display_name=f"Synthetic TD native {campaign}", writer=WriterRole.DM,
        package_lock=candidate.package_lock, turn_id="turn",
        participants=(Participant(
            participant_id="hex", kind=ARTIFACT["kind"], package_id=NS, package_version=PRIMARY["version"],
            package_sha256=PRIMARY["content_sha256"], schema_id=ARTIFACT["schema_id"],
            schema_sha256=ARTIFACT["schema_sha256"], validation_status=ParticipantValidationStatus.VALIDATED,
            data=CHARACTER["artifact"]),),
        initial_state=tuple(StateValue(NS, key.removeprefix(NS + "."), value)
                            for key, value in initial_state.items())))
    owner.create_agent_session(campaign_id=campaign, session_id="panel-gm", role=WriterRole.DM,
                               provider_id="synthetic", model_id="synthetic")


def request(campaign: str, surface: str, action: str, operation: str, revision: int, selection: dict,
            confirmation: str | None = None, preview_only: bool = False) -> dict:
    return {"campaign_id": campaign, "session_id": None, "operation_id": operation, "expected_revision": revision,
            "source": {"kind": "panel", "surface_id": surface, "action_id": action},
            "selection": selection, "confirmation": confirmation, "preview_only": preview_only}


def controls_steps(act) -> None:  # noqa: ANN001
    revision = 0
    for index, (action, actor) in enumerate((("stance-crouched", "vesper"), ("stance-standing", "vesper"),
                                              ("reload-retain", "hex"))):
        def ask(**changes: object) -> dict:
            return request("td-native", "operations.character", action, f"qa-{index}-{action}", revision,
                           {"actor": actor}, **changes)
        preview = act(f"{action} previewed", ask(preview_only=True))
        token = preview.get("confirmation")
        receipt = act(f"{action} executed", ask(confirmation=token))
        assert receipt.status.value == "committed", (action, thaw_json_value(receipt.result))
        act(f"{action} retried exactly", ask(confirmation=token))
        revision = receipt.resulting_revision
    try:
        act("an enemy selected through the panel", request(
            "td-native", "operations.character", "stance-standing", "hostile-rejected", revision,
            {"actor": "hostile_alpha"}, preview_only=True))
    except Exception:  # noqa: BLE001 - act records the failure; nothing raises here
        raise


def cover_case(orientation: str, stance: str, target: list, origin: list):
    case = deepcopy(SCENE)
    scene = case["initial_state"][NS + ".state"]["spatial_scene"]
    entities = case["initial_state"][NS + ".entities"]
    for ident, point, posture in (("hex", origin, "STANDING"), ("hostile_alpha", target, stance)):
        height = HEIGHTS[posture]
        entities[ident].update(position_cell=[int(point[0]), int(point[1])], stance=posture,
                               center=[point[0], point[1], height * 0.5],
                               muzzle=[point[0] + 0.41, point[1], height * 0.7777777777777778])
        body = next(item for item in scene["entities"] if item["id"] == ident)
        body.update(position=point, height=height)
        body["metadata"]["player"]["stance"] = posture.lower()
        if ident == "hex":
            dx, dy = target[0] - point[0], target[1] - point[1]
            length = math.hypot(dx, dy)
            direction = [dx / length, dy / length]
            entities[ident]["muzzle"] = [point[0] + direction[0] * 0.41, point[1] + direction[1] * 0.41,
                                         height * 0.7777777777777778]
            body["facing"] = direction
    for body in scene["entities"]:
        if body["id"] not in ("hex", "hostile_alpha"):
            body["active"] = False
    selection = {"actor": "hex", "target": "hostile_alpha", "aim_point": list(entities["hostile_alpha"]["center"])}

    def setup(owner: AuthorityOwner) -> None:
        create(owner, "cover", case["initial_state"])
        surface = next(item for item in owner.campaign_panels("cover")["surfaces"] if item["id"] == "operations.map")
        selection["map_revision"] = surface["data"]["map_revision"]

    def steps(act) -> None:  # noqa: ANN001
        ask = {"campaign": "cover", "surface": "operations.map", "action": "fire", "operation": "native-fire",
               "revision": 0, "selection": selection}
        preview = act("the fire control previewed", request(**ask, preview_only=True))
        receipt = act("the fire control executed", request(**ask, confirmation=preview.get("confirmation")))
        assert receipt.status.value == "committed", (orientation, thaw_json_value(receipt.result))

    return setup, steps


def main() -> None:
    OUT.mkdir(exist_ok=True)
    scenarios = [panel.scenario("controls", lambda owner: create(owner, "td-native", SCENE["initial_state"]),
                                controls_steps)]
    for orientation, stance, target, protected, open_point in (
            ("vertical", "PRONE", [6.5, 2.5, 0], [2.5, 2.5, 0], [8.5, 2.5, 0]),
            ("horizontal", "CROUCHED", [5.5, 6.5, 0], [5.5, 2.5, 0], [5.5, 9.5, 0])):
        for angle, origin in (("protected", protected), ("open", open_point)):
            setup, steps = cover_case(orientation, stance, target, origin)
            scenarios.append(panel.scenario(f"cover-{orientation}-{angle}", setup, steps))
    refused = scenarios[0]["runs"][-1]["outcome"]
    assert "not currently controlled" in refused.get("message", ""), refused
    record = {"python": sys.version.split()[0], "owner_id": panel.OWNER, "fixture": str(FIXTURE.relative_to(ROOT)),
              "scenarios": scenarios}
    (OUT / "runs.json").write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))
    for item in scenarios:
        print(item["name"], [(run["name"], "ok" if "ok" in run["outcome"] else run["outcome"].get("message"))
                             for run in item["runs"]])


if __name__ == "__main__":
    main()
