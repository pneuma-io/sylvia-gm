"""Package activation through Python's owner: `AuthorityOwner.activate_package`.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_activation_runs.py

Each scenario has its own base (`activation/<scenario>/base.sqlite3.gz`), made from
`tests/test_alpha_f3_package_activation.py`'s fixtures:
- `versioned`: the clockwork Ruleset installed at versions 1 and 2, a campaign on version 1 with
  a DM session. Its steps: activation before the TURN completes, the TURN completed, activation
  while the session's work is held, a migration that raises, one that returns a flat key and one
  that returns an undeclared namespace, a reserved `compatible-update-` identity, a stale
  revision, a stale lock, a missing candidate, a failure before the commit, the activation, its
  replay, a conflicting replay, and a second activation back to version 1;
- `dotted`: an empty campaign activating a dotted two-package closure with new state, replayed;
- `undeclared` and `ambiguous`: that activation refused for undeclared and ambiguous state;
- `rolled-back`, `durable`, `incoherent`: the commit raising after it rolled back, after it
  committed, and after the campaign changed outside it (the test's `_ActivationCommitProxy`);
- `lost-ack`: `_after_activation_commit` raising after a durable commit, then replayed.

A replay repeats the lock its activation was given (`"previous"`); a replay whose migration
raises shows the migration is never run again.

Each step records its answer or failure, with the candidate, lock and migration it used
resolved; `final.sqlite3.gz` is each database after its steps. Reference tooling only.
"""

from __future__ import annotations

import dataclasses
import enum
import gzip
import json
import sqlite3
import sys
import tempfile
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[3]
sys.path.insert(0, str(REPOSITORY / "src"))
sys.path.insert(0, str(REPOSITORY))

from sylvia_gm.application.authority import AuthorityOwner, CampaignCreate  # noqa: E402
from sylvia_gm.domain.authority import PackageLock, WriterRole  # noqa: E402
from sylvia_gm.domain.package_library import ActivationCommand  # noqa: E402
from tests import test_alpha_f3_package_activation as f3  # noqa: E402

OUT = HERE / "activation"
OWNER = "owner-f3"
CAMPAIGN = "campaign-f3-activation"
TURN = "turn-f3-activation"
PRIMARY, SETTING = "synthetic.rules-core.v1", "synthetic.campaign-setting.v1"

MIGRATIONS: dict[str, Callable[[Mapping[str, object]], object]] = {
    "plus100": lambda state: {**state, "clockwork.counter": int(state["clockwork.counter"]) + 100},  # type: ignore[call-overload]
    "identity": lambda state: dict(state),
    "raise": lambda _state: (_ for _ in ()).throw(RuntimeError("migration failed")),
    "flat": lambda _state: {"counter": 1},
    "undeclared": lambda state: {**state, "other.counter": 1},
    "initialize": lambda _state: {f"{PRIMARY}.state": {"ready": True}, f"{SETTING}.state": {"ready": True}},
    "unknown-package": lambda _state: {"synthetic.unknown.state": {}},
    "nested-package": lambda _state: {"synthetic.rules.setting.state": {}},
}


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


def versioned(owner: AuthorityOwner, *, complete: bool, state: int = 4) -> dict[str, str]:
    old_record, old_files = f3._clockwork("1", payload=b'{"revision":1}')
    new_record, new_files = f3._clockwork("2", payload=b'{"revision":2}')
    old = f3._install(owner, ((old_record, old_files),), "old")
    new = f3._install(owner, ((new_record, new_files),), "new")
    f3._campaign(owner, old, state=state)
    owner.create_agent_session(campaign_id=CAMPAIGN, session_id="gm", role=WriterRole.DM,
                               provider_id="synthetic", model_id="synthetic")
    if complete:
        f3._complete(owner, CAMPAIGN)
    return {"old": old.candidate_id, "new": new.candidate_id}


def dotted(owner: AuthorityOwner, closure: object) -> dict[str, str]:
    candidate = f3._install(owner, closure, "dotted-closure")
    owner.create_campaign(CampaignCreate(
        campaign_id=CAMPAIGN, display_name="Empty dotted activation", writer=WriterRole.DM,
        package_lock=PackageLock(entries=()), turn_id=TURN,
    ))
    f3._complete(owner, CAMPAIGN)
    return {"new": candidate.candidate_id}


def activate(name: str, **overrides: object) -> dict[str, object]:
    return {"op": "activate", "activation_id": name, "candidate": "new", "expected_revision": 0,
            "expected_lock": "current", "migration_id": "migration-clockwork-v1-v2", "migration": "plus100",
            **overrides}


SCENARIOS: dict[str, tuple[Callable[[AuthorityOwner], dict[str, str]], list[dict[str, object]]]] = {
    "versioned": (lambda owner: versioned(owner, complete=False), [
        activate("before-completion"),
        {"op": "complete"},
        activate("while-working", holding="gm"),
        activate("migration-raises", migration="raise"),
        activate("migration-flat", migration="flat"),
        activate("migration-undeclared", migration="undeclared"),
        activate("reserved-identity", migration_id="compatible-update-" + "0" * 64),
        activate("stale-revision", expected_revision=5),
        activate("stale-lock", expected_lock="lock-f3-not-current"),
        activate("missing-candidate", candidate="candidate-f3-missing"),
        activate("precommit-fails", fault="before"),
        activate("activation-f3"),
        activate("activation-f3", expected_lock="previous"),
        activate("activation-f3", expected_lock="previous", expected_revision=999),
        activate("activation-back", candidate="old", expected_revision=1, migration="identity"),
    ]),
    "dotted": (lambda owner: dotted(owner, f3._dotted_package_closure()), [
        activate("activation-dotted-closure", migration_id="initialize-dotted-closure", migration="initialize"),
        activate("activation-dotted-closure", migration_id="initialize-dotted-closure", migration="raise",
                 expected_lock="previous"),
    ]),
    "undeclared": (lambda owner: dotted(owner, f3._dotted_package_closure()), [
        activate("activation-undeclared", migration="unknown-package"),
    ]),
    "ambiguous": (lambda owner: dotted(owner, f3._dotted_package_closure(
        primary_id="synthetic.rules", setting_id="synthetic.rules.setting")), [
        activate("activation-ambiguous", migration="nested-package"),
    ]),
    "rolled-back": (lambda owner: versioned(owner, complete=True, state=6), [
        activate("commit-before-durable", fault="rolled-back"),
    ]),
    "durable": (lambda owner: versioned(owner, complete=True, state=7), [
        activate("commit-durable-lost-ack", fault="durable"),
    ]),
    "incoherent": (lambda owner: versioned(owner, complete=True, state=8), [
        activate("commit-incoherent", fault="incoherent"),
    ]),
    "lost-ack": (lambda owner: versioned(owner, complete=True, state=1), [
        activate("stable-activation", fault="after"),
        activate("stable-activation", expected_lock="previous", migration="raise"),
    ]),
}


LOCKS: list[str] = []  # the lock each activation step used, so a replay repeats it ("previous")


def run(owner: AuthorityOwner, step: dict[str, object], candidates: dict[str, str]) -> dict[str, object]:
    if step["op"] == "complete":
        owner.complete_turn(CAMPAIGN, TURN)
        return {"ok": None}
    candidate = candidates.get(str(step["candidate"]), str(step["candidate"]))
    lock = {"current": lambda: owner.current_package_lock(CAMPAIGN).lock_id,
            "previous": lambda: LOCKS[-1]}.get(str(step["expected_lock"]), lambda: str(step["expected_lock"]))()
    LOCKS.append(lock)
    step["candidate"], step["expected_lock"] = candidate, lock
    command = ActivationCommand(
        campaign_id=CAMPAIGN, candidate_id=candidate, activation_id=str(step["activation_id"]),
        expected_revision=int(step["expected_revision"]),  # type: ignore[arg-type]
        expected_lock_id=lock, migration_id=str(step["migration_id"]),
    )
    migration = MIGRATIONS[str(step["migration"])]
    store = owner._store
    fault = step.get("fault")
    saved_connect = store._connect
    try:
        if fault == "before":
            store._before_activation_commit = lambda: (_ for _ in ()).throw(RuntimeError("precommit failed"))  # type: ignore[method-assign]
        elif fault == "after":
            store._after_activation_commit = lambda: (_ for _ in ()).throw(RuntimeError("lost acknowledgement"))  # type: ignore[method-assign]
        elif fault in ("rolled-back", "durable", "incoherent"):
            mode = "rollback" if fault == "rolled-back" else str(fault)
            store._connect = lambda: f3._ActivationCommitProxy(  # type: ignore[method-assign]
                saved_connect(), activation_id=command.activation_id, mode=mode, campaign_id=CAMPAIGN)
        if step.get("holding"):
            with owner.agent_session_work(str(step["holding"])):
                result = owner.activate_package(command, migration)  # type: ignore[arg-type]
        else:
            result = owner.activate_package(command, migration)  # type: ignore[arg-type]
    except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
        return {"error": type(error).__name__, "code": getattr(error, "code", None), "message": str(error)}
    finally:
        store._connect = saved_connect  # type: ignore[method-assign]
        for hook in ("_before_activation_commit", "_after_activation_commit"):
            store.__dict__.pop(hook, None)
    return {"ok": plain(result)}


def checkpoint(database: Path) -> None:
    connection = sqlite3.connect(database)
    connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    connection.close()


def main() -> None:
    OUT.mkdir(exist_ok=True)
    scenarios = []
    for name, (setup, steps) in SCENARIOS.items():
        folder = OUT / name
        folder.mkdir(exist_ok=True)
        steps = [dict(step) for step in steps]
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
            database = Path(scratch) / "authority.sqlite3"
            with AuthorityOwner.open(database, OWNER) as owner:
                candidates = setup(owner)
            checkpoint(database)
            (folder / "base.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
            with AuthorityOwner.open(database, OWNER) as owner:
                runs = [{"step": step, "outcome": run(owner, step, candidates)} for step in steps]
            checkpoint(database)
            (folder / "final.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
        scenarios.append({"name": name, "runs": runs})
    record = {"python": sys.version.split()[0], "owner_id": OWNER, "campaign_id": CAMPAIGN, "turn_id": TURN,
              "scenarios": scenarios}
    (OUT / "activation_runs.json").write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
