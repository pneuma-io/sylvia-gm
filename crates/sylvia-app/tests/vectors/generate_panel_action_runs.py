"""A player's panel control through Python's owner: `player_action` with a `panel` source on
`tests/test_player_actions.py`'s synthetic coordinate-map control.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_panel_action_runs.py

Twenty-three scenarios, each on its own base (`panel_action/<scenario>/base.sqlite3.gz`, made by
`_create`) with its own final database (`final.sqlite3.gz`):

- `plain`: the move, its replay, a conflicting replay, an unknown surface and action, selections
  the map refuses, and a preview;
- `confirmed` (confirmation required): the preview, the move without its token, the confirmed
  move, its replay, and an old preview's token used at a later revision;
- `choice` (a route choice): the move reserving its choice, and its replay;
- `coordinate` (`tests/test_coordinate_map_ui.py`'s coordinate map): an exact 3D aim point, its
  replay, an aim off the map and a stale map revision;
- `reference` (`tests/test_coordinate_actor_references.py`'s declared actor reference): the move
  binding the selected body to its mechanical actor, and a body without a reference;
- `party` (`tests/test_party_action_control.py`'s single-character control, with a player control
  scope): party, map and fixed actions for an uncontrolled companion and a hidden member, the
  preview naming the controlled actor, then the controlled member's party and map moves;
- seventeen from `tests/test_player_action_availability.py`, each on that test's own `_create`
  arguments: a read-only text preview (`preview`), the preview scalar budget (`budget_24`,
  `budget_25`), a spent action and its old card (`spent`), a runtime precondition
  (`precondition`), invalid or impure checks (`bad_check_*`), a known and a hidden actor checked
  in one batch, also while the GM session works (`batch`, a step's `holding_session`), path
  binding around a hidden occupant (`path`, `hidden_occupant_*`), the confirmation bound to the
  known intent (`known_intent`), route cost readiness (`route`) and queries that would mutate or
  roll (`impure_query_*`).

Each step records its answer (a receipt, an awaiting-choice receipt or the preview) or the
failure's class, code and message. It writes `panel_action/panel_action_runs.json`;
`tests/panel_action.rs` replays every scenario on the Rust owner. Reference tooling only.
"""

from __future__ import annotations

import contextlib
import copy
import dataclasses
import enum
import gzip
import io
import json
import sqlite3
import sys
import tempfile
from collections.abc import Mapping, Sequence
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[3]
sys.path.insert(0, str(REPOSITORY / "src"))
sys.path.insert(0, str(REPOSITORY))

from sylvia_gm.application.authority import AuthorityOwner  # noqa: E402
from sylvia_gm.application.authority import CampaignCreate  # noqa: E402
from sylvia_gm.domain.authority import StateValue, WriterRole, owned_payload  # noqa: E402
from tests.test_coordinate_actor_references import reference_archive, scene_with_actor_reference  # noqa: E402
from tests.test_coordinate_map_ui import coordinate_archive  # noqa: E402
from tests import test_player_action_availability as availability_tests  # noqa: E402
from tests.test_party_action_control import _campaign as party_campaign  # noqa: E402
from tests.test_result_card_actions import CARD  # noqa: E402
from tests.test_player_actions import _create  # noqa: E402
from tests.test_tactical_grid_ui import _scene  # noqa: E402

OUT = HERE / "panel_action"
OWNER = "owner"


def plain(value: object) -> object:
    if dataclasses.is_dataclass(value) and not isinstance(value, type):
        out: dict[str, object] = {"__class__": type(value).__name__}
        for field in dataclasses.fields(value):
            out[field.name] = plain(getattr(value, field.name))
        return out
    if isinstance(value, enum.Enum):
        return value.value
    if isinstance(value, Mapping):
        return {str(key): plain(item) for key, item in value.items()}
    if isinstance(value, Sequence) and not isinstance(value, (str, bytes, bytearray)):
        return [plain(item) for item in value]
    return value


def owner_call(owner: AuthorityOwner, request: dict[str, object]) -> object:
    """The step's owner call: `player_action`, or (`op`) `panel_action_receipt` or
    `player_action_availability`, which only read."""
    op = request.get("op", "player_action")
    fields = {key: value for key, value in request.items() if key != "op"}
    if op == "receipt":
        source = fields["source"]
        return owner.panel_action_receipt(
            campaign_id=fields["campaign_id"], surface_id=source["surface_id"],  # type: ignore[index]
            panel_action_id=source["action_id"], operation_id=fields["operation_id"],  # type: ignore[index]
            expected_revision=fields["expected_revision"], selection=fields["selection"],
            session_id=fields["session_id"])
    if op == "availability":
        return owner.player_action_availability(
            campaign_id=fields["campaign_id"], expected_revision=fields["expected_revision"],
            requests=fields["requests"])
    return owner.player_action(**fields)


def checkpoint(database: Path) -> None:
    connection = sqlite3.connect(database)
    connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    connection.close()


def request(**changes: object) -> dict[str, object]:
    out: dict[str, object] = {
        "campaign_id": "campaign", "session_id": "gm", "operation_id": "move", "expected_revision": 0,
        "source": {"kind": "panel", "surface_id": "operations.map", "action_id": "move"},
        "selection": {"actor": "operator", "destination": [4, 4], "map_revision": 7},
        "confirmation": None, "preview_only": False,
    }
    out.update(changes)
    return out


def scenario(name: str, setup, steps) -> dict[str, object]:  # noqa: ANN001
    folder = OUT / name
    folder.mkdir(parents=True, exist_ok=True)
    runs: list[dict[str, object]] = []
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        database = Path(scratch) / "authority.sqlite3"
        with AuthorityOwner.open(database, OWNER) as owner:
            setup(owner)
        checkpoint(database)
        (folder / "base.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
        with AuthorityOwner.open(database, OWNER) as owner:

            def act(step_name: str, step_request: dict[str, object], holding: str | None = None) -> object:
                answer = None
                work = owner.agent_session_work(holding) if holding else contextlib.nullcontext()
                try:
                    with work:
                        answer = owner_call(owner, step_request)
                    outcome: dict[str, object] = {"ok": plain(answer)}
                except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
                    outcome = {"error": type(error).__name__, "code": getattr(error, "code", None),
                               "message": str(error)}
                runs.append({"name": step_name, "request": plain(step_request), "outcome": outcome,
                             **({"holding_session": holding} if holding else {})})
                return answer

            steps(act)
        checkpoint(database)
        (folder / "final.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
    return {"name": name, "runs": runs}


def availability(expected_revision: int, *requests: dict[str, object], **changes: object) -> dict[str, object]:
    return {"op": "availability", "campaign_id": "campaign", "expected_revision": expected_revision,
            "requests": list(requests), **changes}


def check(source: dict[str, object] | None = None, selection: object = None) -> dict[str, object]:
    return {"source": source or {"kind": "panel", "surface_id": "operations.map", "action_id": "move"},
            "selection": selection}


MOVE = {"actor": "operator", "destination": [4, 4], "map_revision": 7}


def plain_steps(act) -> None:  # noqa: ANN001
    act("a receipt before the move", request(op="receipt"))
    act("the checks before the move", availability(
        0, check(selection=MOVE), check(selection={**MOVE, "destination": [99, 99]}),
        check(selection={**MOVE, "destination": "north"}), check(selection=None),
        check({"kind": "panel", "surface_id": "nowhere", "action_id": "move"}, MOVE),
        check({"kind": "panel", "surface_id": "operations.map", "action_id": "fly"}, MOVE),
        check({"kind": "result_card", "action_id": "nothing", "button_index": 0}),
        {"source": "not a source", "selection": None}))
    act("checks that are not a list", availability(0, requests={"source": None, "selection": None}))
    act("a check with another key", availability(0, {"source": None, "selection": None, "extra": 1}))
    act("too many checks", availability(0, *[check(selection=MOVE)] * 257))
    act("a preview", request(preview_only=True))
    act("the move", request())
    act("its replay", request())
    act("its receipt", request(op="receipt"))
    act("its receipt for another selection", request(op="receipt", selection={**MOVE, "destination": [5, 4]}))
    act("its receipt from another session", request(op="receipt", session_id="nobody"))
    act("a receipt for an operation never run", request(op="receipt", operation_id="never"))
    act("the checks at a stale revision", availability(0, check(selection=MOVE)))
    act("the checks after the move", availability(1, check(selection=MOVE), check(selection={**MOVE, "actor": "nobody"})))
    act("a conflicting replay", request(selection={"actor": "operator", "destination": [5, 4], "map_revision": 7}))
    act("an unknown surface", request(operation_id="other-surface", expected_revision=1,
                                      source={"kind": "panel", "surface_id": "nowhere", "action_id": "move"}))
    act("an unknown action", request(operation_id="other-action", expected_revision=1,
                                     source={"kind": "panel", "surface_id": "operations.map", "action_id": "fly"}))
    act("a destination off the map", request(operation_id="off-map", expected_revision=1,
                                             selection={"actor": "operator", "destination": [99, 99], "map_revision": 7}))
    act("a destination that is not a point", request(operation_id="not-a-point", expected_revision=1,
                                                     selection={"actor": "operator", "destination": "north", "map_revision": 7}))
    # `tests/test_player_preflight_refusal.py`: a boolean in an integer selection is refused.
    for value in (True, False):
        boolean = {"actor": "operator", "destination": [value, 4], "map_revision": 7}
        act(f"the checks with {value} in the destination", availability(1, check(selection=boolean)))
        act(f"{value} in the destination", request(operation_id=f"boolean-{value}", expected_revision=1,
                                                   selection=boolean))
        act(f"its receipt with {value}", request(op="receipt", operation_id=f"boolean-{value}",
                                                  expected_revision=1, selection=boolean))
    act("a stale revision", request(operation_id="stale", expected_revision=0))


def confirmed_steps(act) -> None:  # noqa: ANN001
    preview = act("the preview", request(preview_only=True))
    token = preview["confirmation"]  # type: ignore[index]
    act("the move without its token", request())
    act("the confirmed move", request(confirmation=token))
    act("its replay", request(confirmation=token))
    later = act("a later preview", request(operation_id="later", expected_revision=1, preview_only=True))
    act("an old token at the later revision", request(operation_id="later", expected_revision=1, confirmation=token))
    act("the later move confirmed", request(operation_id="later", expected_revision=1,
                                            confirmation=later["confirmation"]))  # type: ignore[index]


def choice_steps(act) -> None:  # noqa: ANN001
    act("the move reserving its choice", request())
    act("its replay", request())
    act("its awaiting receipt", request(op="receipt"))
    act("its awaiting receipt for another selection", request(op="receipt", selection={**MOVE, "destination": [5, 4]}))
    act("the checks while the choice waits", availability(0, check(selection=MOVE)))
    act("a preview while it waits", request(preview_only=True))


def coordinate_setup(owner: AuthorityOwner, archive: bytes = b"", scene: object = None) -> None:
    installed = owner.install_package_archive(io.BytesIO(archive or coordinate_archive()),
                                              install_id="coordinate-install")
    owner.create_campaign(CampaignCreate(
        campaign_id="campaign", display_name="Synthetic coordinate test", writer=WriterRole.DM,
        package_lock=installed.package_lock, turn_id="coordinate-turn",
        initial_state=(StateValue("synthetic.coordinate", "state", {
            "spatial_scene": scene if scene is not None else _scene(),
            "last_actor": None, "last_destination": None}),)))


def coordinate_steps(act) -> None:  # noqa: ANN001
    aim = {"actor": "operator", "aim_point": [2.125, 1.375, 0.75], "map_revision": 7}
    act("the coordinate checks", availability(0, check(selection=aim), check(selection={**aim, "aim_point": [99.0, 99.0, 0.0]})))
    act("the coordinate move", request(session_id=None, operation_id="coordinate-move", selection=owned_payload(aim)))
    act("its replay", request(session_id=None, operation_id="coordinate-move", selection=owned_payload(aim)))
    act("an aim point off the map", request(session_id=None, operation_id="off-map", expected_revision=1,
                                            selection={**aim, "aim_point": [99.0, 99.0, 0.0]}))
    act("a stale map revision", request(session_id=None, operation_id="stale-map", expected_revision=1,
                                        selection={**aim, "map_revision": 6}))


def reference_steps(act) -> None:  # noqa: ANN001
    aim = {"actor": "operator", "aim_point": [2.125, 1.375, 0.75], "map_revision": 7}
    act("a preview naming the mechanical actor", request(session_id=None, operation_id="refs-move", selection=aim,
                                                        preview_only=True))
    act("the move bound to its mechanical actor", request(session_id=None, operation_id="refs-move", selection=aim))
    act("a body without a reference", request(session_id=None, operation_id="refs-ambusher", expected_revision=1,
                                              selection={**aim, "actor": "ambusher"}))


def party_steps(act) -> None:  # noqa: ANN001
    party = {"kind": "panel", "surface_id": "party", "action_id": "move"}
    act("the party checks", availability(
        0, check(party, {"actor": "operator"}), check(party, {"actor": "bravo"}), check(party, {"actor": "hidden"}),
        check(selection={"actor": "bravo", "destination": [4, 4], "map_revision": 7}),
        check({"kind": "panel", "surface_id": "party", "action_id": "move-bravo"})))
    act("an uncontrolled companion", request(operation_id="party-bravo", source=party, selection={"actor": "bravo"}))
    act("a hidden member", request(operation_id="party-hidden", source=party, selection={"actor": "hidden"}))
    act("the map for an uncontrolled companion", request(operation_id="map-bravo",
                                                         selection={"actor": "bravo", "destination": [4, 4], "map_revision": 7}))
    act("a fixed action for an uncontrolled companion", request(
        operation_id="fixed-bravo", selection=None,
        source={"kind": "panel", "surface_id": "party", "action_id": "move-bravo"}))
    act("the party preview with its actor", request(operation_id="party-operator", source=party,
                                                    selection={"actor": "operator"}, preview_only=True))
    act("the controlled member", request(operation_id="party-operator", source=party, selection={"actor": "operator"}))
    act("the map for the controlled member", request(operation_id="map-operator", expected_revision=1,
                                                     selection={"actor": "operator", "destination": [4, 4], "map_revision": 7}))


# `tests/test_player_action_availability.py`: read-only controls, each scenario on that test's own
# `_create` arguments (its helpers imported, not copied).
def at(destination: list[int]) -> dict[str, object]:
    return {"actor": "operator", "destination": destination, "map_revision": 7}


def checks_at(revision: int, *destinations: list[int]) -> dict[str, object]:
    return availability(revision, *(check(selection=at(destination)) for destination in destinations))


def preview_steps(act) -> None:  # noqa: ANN001
    act("the checks with a preview", checks_at(0, [4, 4], [5, 4]))


def budget_steps(act) -> None:  # noqa: ANN001
    act("the checks with a calculated preview", checks_at(0, [4, 4]))


def spent_steps(act) -> None:  # noqa: ANN001
    card = {"kind": "result_card", "action_id": "move", "button_index": 0}
    act("the checks before the move", checks_at(0, [4, 4]))
    act("a preview before the move", request(preview_only=True))
    act("the move", request())
    act("the checks after the move", checks_at(1, [4, 4]))
    act("the move's retry", request())
    act("the checks at the old revision", checks_at(0, [4, 4]))
    act("the card's preview", request(operation_id="card-move", expected_revision=1, source=card,
                                      selection=None, preview_only=True))
    act("the card's click", request(operation_id="card-move", expected_revision=1, source=card, selection=None))
    act("another move", request(operation_id="another-move", expected_revision=1))


def precondition_steps(act) -> None:  # noqa: ANN001
    act("the checks against the precondition", checks_at(0, [4, 4], [5, 4]))
    act("a preview the precondition refuses", request(preview_only=True, selection=at([5, 4])))


def failing_check_steps(act) -> None:  # noqa: ANN001
    act("the checks", checks_at(0, [4, 4]))
    act("the move", request())


def batch_steps(act) -> None:  # noqa: ANN001
    both = availability(0, check(selection=at([4, 4])), check(selection={**at([4, 4]), "actor": "ambusher"}))
    act("the checks for a known and a hidden actor", both)
    act("the checks while the GM session works", both, holding="gm")
    act("the checks again", both)


def path_steps(act) -> None:  # noqa: ANN001
    act("the checks past a hidden occupant", checks_at(0, [7, 2]))
    act("the move routed around it", request(selection=at([7, 2])))


def hidden_occupant_steps(act) -> None:  # noqa: ANN001
    preview = act("a preview onto the hidden occupant", request(preview_only=True, selection=at([6, 2])))
    act("the checks onto it", checks_at(0, [6, 2]))
    token = preview.get("confirmation") if isinstance(preview, Mapping) else None
    act("the move onto it", request(selection=at([6, 2]), confirmation=token))


def known_intent_steps(act) -> None:  # noqa: ANN001
    preview = act("the preview", request(preview_only=True, selection=at([7, 2])))
    act("the same preview again", request(preview_only=True, selection=at([7, 2])))
    token = preview.get("confirmation") if isinstance(preview, Mapping) else None
    for name, change in (
        ("no token", {"confirmation": None}),
        ("an invalid token", {"confirmation": "invalid"}),
        ("the token under another operation", {"operation_id": "another-move", "confirmation": token}),
        ("the token for another destination", {"selection": at([7, 3]), "confirmation": token}),
        ("the token at a later revision", {"expected_revision": 1, "confirmation": token}),
    ):
        act(name, request(**{"selection": at([7, 2]), **change}))
    act("the confirmed move", request(selection=at([7, 2]), confirmation=token))
    act("its retry without the token", request(selection=at([7, 2])))


def route_steps(act) -> None:  # noqa: ANN001
    act("the route checks", checks_at(0, [2, 2], [4, 4], [3, 2], [6, 2]))
    act("a move with no route", request(selection=at([6, 2])))
    act("a move too far", request())
    act("the affordable move", request(selection=at([2, 2])))


def invalid_query_steps(act) -> None:  # noqa: ANN001
    act("the checks", checks_at(0, [4, 4]))
    act("the move", request())


def route_controls_with(change: dict[str, object]) -> dict[str, object]:
    controls = copy.deepcopy(availability_tests._route_controls())  # noqa: SLF001
    controls.update(change)
    return controls


def availability_scenarios() -> list[dict[str, object]]:
    tests = availability_tests
    text_preview = {
        "checks": [{"condition": "destination[0] < 5", "reason": "Destination unavailable"}],
        "calculations": [{"set": {"field": "_selected", "value": "actor"}}],
        "preview": {"version": 1, "title": "Selected actor", "summary": [
            {"label": "Actor", "value": {"path": "context._selected"}}]},
    }

    def budget(count: int) -> dict[str, object]:
        return {"calculations": [{"set": {"field": f"_value_{index}", "value": str(index)}} for index in range(count)],
                "preview": {"version": 1, "summary": [
                    {"label": "Last value", "value": {"path": f"context._value_{count - 1}"}}]}}

    def restrict(runtime) -> None:  # noqa: ANN001
        runtime["tools"]["move_unit"]["pre_conditions"] = [{
            "condition": "destination[0] < 5", "error": "Private mechanic detail"}]

    bad_checks = [
        [{"condition": "roll('d20') > 10", "reason": "Needs a roll"}],
        [{"condition": "missing.value > 0", "reason": "Missing value"}],
        [{"condition": "true", "reason": "Should fail", "effects": []}],
    ]
    impure = [
        {"queries": [{"spatial_mutation": {}, "store_as": "_path"}]},
        {"calculations": [{"set": {"field": "state.ap", "value": "10"}}]},
        {"calculations": [{"set": {"field": "_route_ap", "value": "roll('d20')"}}]},
    ]
    return [
        scenario("preview", lambda owner: _create(owner, controls=text_preview), preview_steps),
        *(scenario(f"budget_{count}", lambda owner, count=count: _create(owner, controls=budget(count)), budget_steps)
          for count in (24, 25)),
        scenario("spent", lambda owner: _create(
            owner, runtime_edit=tests._one_move, initial_last_actor="", card=CARD,  # noqa: SLF001
            controls={"checks": [{"condition": "previous_actor != 'operator'",
                                  "reason": "This action is already spent"}]}), spent_steps),
        scenario("precondition", lambda owner: _create(owner, runtime_edit=restrict), precondition_steps),
        *(scenario(f"bad_check_{index}", lambda owner, checks=checks: _create(owner, controls={"checks": checks}),
                   failing_check_steps) for index, checks in enumerate(bad_checks)),
        scenario("batch", lambda owner: _create(owner), batch_steps),
        scenario("path", lambda owner: _create(owner, path_binding=True), path_steps),
        *(scenario(f"hidden_occupant_{confirmation}", lambda owner, confirmation=confirmation: _create(
            owner, path_binding=True, controls={"confirmation": confirmation}), hidden_occupant_steps)
          for confirmation in ("none", "required")),
        scenario("known_intent", lambda owner: _create(
            owner, path_binding=True, controls={"confirmation": "required"}), known_intent_steps),
        scenario("route", lambda owner: _create(owner, controls=tests._route_controls()), route_steps),  # noqa: SLF001
        *(scenario(f"impure_query_{index}", lambda owner, change=change: _create(
            owner, controls=route_controls_with(change)), invalid_query_steps) for index, change in enumerate(impure)),
    ]


def main() -> None:
    OUT.mkdir(exist_ok=True)
    scenarios = [
        scenario("plain", lambda owner: _create(owner), plain_steps),
        scenario("confirmed", lambda owner: _create(owner, controls={"confirmation": "required"}), confirmed_steps),
        scenario("choice", lambda owner: _create(owner, choice=True), choice_steps),
        scenario("coordinate", coordinate_setup, coordinate_steps),
        scenario("reference", lambda owner: coordinate_setup(owner, reference_archive(), scene_with_actor_reference()),
                 reference_steps),
        scenario("party", lambda owner: party_campaign(owner, "single"), party_steps),
        *availability_scenarios(),
    ]
    record = {"python": sys.version.split()[0], "owner_id": OWNER, "scenarios": scenarios}
    (OUT / "panel_action_runs.json").write_bytes(
        (json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
