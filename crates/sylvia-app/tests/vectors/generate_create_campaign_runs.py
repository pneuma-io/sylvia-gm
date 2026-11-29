"""Campaign creation through Python's owner: `AuthorityOwner.create_campaign(CampaignCreate)`.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_create_campaign_runs.py

Two scenarios, each on its own base (`create_campaign/<scenario>/base.sqlite3.gz`):
- `clockwork`: `tests/test_alpha_f3_package_publication.py`'s clockwork Ruleset installed. A
  named campaign with starting state, an unnamed one (`uuid.uuid4`, seeded here), a Builder
  campaign and an archived one with no writer; refused: blank and padded names, a padded TURN,
  a handoff without its session and a paired handoff, an incompatible lifecycle and writer, an
  unsafe state payload, a state namespace no package owns, and a campaign identity taken;
- `characters`: `tests/test_builder_library.py`'s character packages (content declarations, so
  the schema advances first). A campaign with a validated character and its state; refused: a
  quarantined character, a character from a package outside the lock, and an unsafe character;
  then an archived and a Builder campaign on the current schema (its lifecycle state rows).
  The `clockwork` base stays below the current schema, so its rows are the older ones.

Each step records its answer or failure, with the lock it used resolved to the candidate's;
`final.sqlite3.gz` is each database after its steps. Reference tooling only.
"""

from __future__ import annotations

import dataclasses
import enum
import gzip
import json
import random
import sqlite3
import sys
import tempfile
import uuid
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[3]
sys.path.insert(0, str(REPOSITORY / "src"))
sys.path.insert(0, str(REPOSITORY))

# `_create_campaign` names an unnamed campaign with `uuid.uuid4()`; seeded, so every run records
# the same identities (the owner never reads their value).
_IDENTITIES = random.Random(20261130)
uuid.uuid4 = lambda: uuid.UUID(int=_IDENTITIES.getrandbits(128), version=4)  # type: ignore[assignment]

from sylvia_gm.application.authority import AuthorityOwner, CampaignCreate  # noqa: E402
from sylvia_gm.domain.authority import LifecycleState, Participant, StateValue, WriterRole  # noqa: E402
from tests.test_alpha_f3_package_publication import _clockwork, _install  # noqa: E402

OUT = HERE / "create_campaign"
OWNER = "create-owner"


def plain(value: object) -> object:
    if dataclasses.is_dataclass(value) and not isinstance(value, type):
        return {field.name: plain(getattr(value, field.name)) for field in dataclasses.fields(value)}
    if isinstance(value, enum.Enum):
        return value.value
    if isinstance(value, Mapping):
        return {str(key): plain(item) for key, item in value.items()}
    if isinstance(value, Sequence) and not isinstance(value, (str, bytes, bytearray)):
        return [plain(item) for item in value]
    return value


def clockwork(owner: AuthorityOwner) -> dict[str, object]:
    return {"candidate": _install(owner, (_clockwork("1"),), "clockwork").candidate_id}


def characters(owner: AuthorityOwner) -> dict[str, object]:
    from tests.test_builder_library import install_character_packages

    seed, _setting = install_character_packages(owner)
    primary = next(e for e in seed.package_lock.entries if e.role.value == "primary")
    manifest = owner._store.exact_package_manifest(primary.package_id, primary.version, primary.sha256)
    schema = manifest.participant_artifacts[0]
    character = {
        "participant_id": "operator", "kind": schema.kind, "package_id": primary.package_id,
        "package_version": primary.version, "data": {"name": "Synthetic operator", "callsign": "Relay"},
        "package_sha256": primary.sha256, "schema_id": schema.schema_id, "schema_sha256": schema.schema_sha256,
        "validation_status": "validated", "adaptation_id": None,
    }
    return {"candidate": seed.candidate_id, "character": character, "namespace": primary.package_id}


def create(name: str | None, **overrides: object) -> dict[str, object]:
    return {"op": "create", "campaign_id": name, "display_name": "Synthetic campaign", "writer": "dm",
            "lifecycle": "active", "turn_id": "turn-one", "participants": [], "initial_state": [],
            "source_handoff_id": None, "session_id": None, **overrides}


STATE = [{"namespace": "clockwork", "key": "counter", "value": 3}]

SCENARIOS: dict[str, tuple[Callable[[AuthorityOwner], dict[str, object]], list[dict[str, object]]]] = {
    "clockwork": (clockwork, [
        create("named", initial_state=STATE),
        create(None, display_name="Unnamed campaign"),
        create("builder", writer="builder", display_name="Builder campaign"),
        create("archived", lifecycle="archived", writer="none", display_name="Archived campaign"),
        create("blank", display_name="   "),
        create("padded", display_name=" Padded "),
        create("padded-turn", turn_id=" turn "),
        create("handoff", source_handoff_id="handoff-1"),
        create("paired", source_handoff_id="handoff-1", session_id="session-1"),
        create("incompatible", lifecycle="archived", writer="dm"),
        create("unsafe-state", initial_state=[{"namespace": "clockwork", "key": "counter",
                                               "value": {"private_reasoning": "hidden"}}]),
        create("unowned-state", initial_state=[{"namespace": "elsewhere", "key": "counter", "value": 1}]),
        create("named"),
    ]),
    "characters": (characters, [
        create("with-character", participants=["character"],
               initial_state=[{"namespace": "<namespace>", "key": "state", "value": {"resources": {"charge": 8}}}]),
        create("quarantined", participants=["character:quarantined"]),
        create("unlocked", participants=["character:unlocked"]),
        create("unsafe-character", participants=["character:unsafe"]),
        create("archived-current", lifecycle="archived", writer="none", display_name="Archived on the current schema"),
        create("builder-current", writer="builder", display_name="Builder on the current schema"),
    ]),
}


def participant(setup: dict[str, object], name: str) -> dict[str, object]:
    character = dict(setup["character"])  # type: ignore[arg-type]
    variant = name.partition(":")[2]
    if variant == "quarantined":
        character.update(participant_id="quarantined", validation_status="quarantined")
    elif variant == "unlocked":
        character.update(participant_id="unlocked", package_id="elsewhere.rules")
    elif variant == "unsafe":
        character.update(participant_id="unsafe", data={"name": "X", "callsign": "Y", "private_notes": "hidden"})
    return character


def run(owner: AuthorityOwner, step: dict[str, object], setup: dict[str, object]) -> dict[str, object]:
    candidate = owner._store.package_candidate(str(setup["candidate"]))
    step["candidate_id"] = setup["candidate"]
    step["participants"] = [participant(setup, str(item)) if isinstance(item, str) else item
                            for item in step["participants"]]  # type: ignore[union-attr]
    step["initial_state"] = [{**item, "namespace": str(setup.get("namespace", item["namespace"]))
                              if item["namespace"] == "<namespace>" else item["namespace"]}
                             for item in step["initial_state"]]  # type: ignore[union-attr]
    try:
        command = CampaignCreate(
            display_name=str(step["display_name"]), writer=WriterRole(step["writer"]),
            package_lock=candidate.package_lock, turn_id=str(step["turn_id"]),
            participants=tuple(Participant(**item) for item in step["participants"]),  # type: ignore[union-attr]
            initial_state=tuple(StateValue(item["namespace"], item["key"], item["value"])
                                for item in step["initial_state"]),  # type: ignore[union-attr]
            lifecycle=LifecycleState(step["lifecycle"]), campaign_id=step["campaign_id"],  # type: ignore[arg-type]
            source_handoff_id=step["source_handoff_id"], session_id=step["session_id"],  # type: ignore[arg-type]
        )
        result = owner.create_campaign(command)
    except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
        return {"error": type(error).__name__, "code": getattr(error, "code", None), "message": str(error)}
    return {"ok": plain(result)}


def checkpoint(database: Path) -> None:
    connection = sqlite3.connect(database)
    connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    connection.close()


def main() -> None:
    OUT.mkdir(exist_ok=True)
    scenarios = []
    for name, (setup_function, steps) in SCENARIOS.items():
        folder = OUT / name
        folder.mkdir(exist_ok=True)
        steps = [dict(step) for step in steps]
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
            database = Path(scratch) / "authority.sqlite3"
            with AuthorityOwner.open(database, OWNER) as owner:
                setup = setup_function(owner)
            checkpoint(database)
            (folder / "base.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
            with AuthorityOwner.open(database, OWNER) as owner:
                runs = [{"step": step, "outcome": run(owner, step, setup)} for step in steps]
            checkpoint(database)
            (folder / "final.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
        scenarios.append({"name": name, "runs": runs})
    record = {"python": sys.version.split()[0], "owner_id": OWNER, "scenarios": scenarios}
    (OUT / "create_campaign_runs.json").write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
