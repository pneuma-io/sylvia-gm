"""A saved mechanics choice committed, narrated and reopened, through Python's owner (lane 1 test
audit, G-CJS-3; `docs/rust-port/test-audit/lane-1.md`).

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_audit_saved_choice_runs.py

`tests/frontend_saved_choice_commit.test.cjs` renders the projections that
`tests/frontend_saved_choice_fixture.py` reads from Python's owner. These steps are that fixture's,
on its own F3 choice package: the opening narration (seeded local text through the owner's
narration attempt), the action awaiting its choice, the projection; the choice answered (`ground`),
its retry, the projection; the response narration, the projection; a reopen and the projection.
Each step records its answer or failure; a projection is recorded field by field.
`audit_saved_choice/base.sqlite3.gz` is the database after `_create`; `final.sqlite3.gz` after the
steps. `tests/audit_saved_choice.rs` replays them. Reference tooling only.
"""

from __future__ import annotations

import gzip
import json
import sqlite3
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path[:0] = [str(ROOT / "src"), str(ROOT), str(HERE)]

import generate_choice_resolution_runs as choices  # noqa: E402
from sylvia_gm.application.authority import AuthorityOwner, ResolveMechanicsChoiceCommand  # noqa: E402
from sylvia_gm.domain.authority import ProseChannel  # noqa: E402
from tests.test_alpha_f3_package_execution import _archive, _choice_runtime_yaml, _command, _create  # noqa: E402

OUT = HERE / "audit_saved_choice"
OWNER = "owner-runtime"
CAMPAIGN = "campaign-runtime"


def checkpoint(database: Path) -> bytes:
    connection = sqlite3.connect(database)
    connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    connection.close()
    return database.read_bytes()


def projections(owner: AuthorityOwner) -> list:
    return [{"kind": item.kind.value, "sequence": item.sequence, "text": item.text,
             "safe_payload": choices.plain(item.safe_payload), "collapsed_by_default": item.collapsed_by_default,
             "provisional": item.provisional, "action_id": item.action_id, "attempt_id": item.attempt_id}
            for item in owner.player_projection(CAMPAIGN)]


def main() -> None:
    OUT.mkdir(exist_ok=True)
    action = _command(revision=0, suffix="saved-ui-choice", steps=3)
    action_json = {"campaign_id": action.campaign_id, "action_id": action.action_id,
                   "idempotency_key": action.idempotency_key, "owner_id": action.owner_id, "writer": "dm",
                   "expected_revision": 0, "turn_id": action.turn_id, "package_id": action.package_id,
                   "tool_name": action.tool_name, "parameters": dict(action.parameters)}
    answer = {"campaign_id": CAMPAIGN, "action_id": action.action_id, "resolution_id": "resolution-ground",
              "owner_id": OWNER, "expected_revision": 0, "choice_id": "signal-response", "option_id": "ground",
              "session_id": None, "choice_sequence": 0}
    steps: list[dict] = []
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        database = Path(scratch) / "authority.sqlite3"
        with AuthorityOwner.open(database, OWNER) as owner:
            _create(owner, _archive(runtime_bytes=_choice_runtime_yaml()))
        (OUT / "base.sqlite3.gz").write_bytes(gzip.compress(checkpoint(database), mtime=0))
        owner_context = AuthorityOwner.open(database, OWNER, disconnect_grace_seconds=1)
        owner = owner_context.__enter__()

        def record(name: str, kind: str, command, call) -> object:  # noqa: ANN001
            value = None
            try:
                value = call()
                outcome = {"ok": choices.plain(value) if kind not in ("projection",) else value}
            except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
                outcome = {"error": type(error).__name__, "code": getattr(error, "code", None), "message": str(error)}
            steps.append({"name": name, "kind": kind, "command": command, "outcome": outcome})
            return value

        def narrate(name: str, attempt: str, text: str, last_action: str | None) -> None:
            command = {"attempt_id": attempt, "turn_id": "turn-runtime", "text": text, "last_action_id": last_action}

            def run() -> None:
                owner.start_narration_attempt(campaign_id=CAMPAIGN, attempt_id=attempt, turn_id="turn-runtime",
                                              cancel=lambda: None, last_action_id=last_action)
                owner.emit_narration_token(CAMPAIGN, attempt, ProseChannel.TALK, text)
                owner.complete_narration_attempt(CAMPAIGN, attempt)
            record(name, "narrate", command, run)

        def projection(name: str) -> list:
            return record(name, "projection", None, lambda: projections(owner))

        narrate("the opening narration", "opening-receipt-regression",
                "The relay hums while you choose how to ground the signal.", None)
        pending = record("the action awaiting its choice", "act", action_json, lambda: owner.execute_action(action))
        assert pending.status == "awaiting_choice"
        pending_view = projection("the projection with the saved choice")
        assert any(item["kind"] == "mechanics_choice" for item in pending_view)
        command = ResolveMechanicsChoiceCommand(**{key: value for key, value in answer.items()
                                                   if key not in ("session_id",)})
        committed = record("the choice answered", "resolve", answer, lambda: owner.resolve_mechanics_choice(command))
        assert committed.status.value == "committed"
        record("the answer retried", "resolve", answer, lambda: owner.resolve_mechanics_choice(command))
        committed_view = projection("the projection after the commit")
        assert any(item["kind"] == "tool_card" for item in committed_view)
        narrate("the response narration", "response-receipt-regression",
                "The grounded relay steadies. You can continue onward.", action.action_id)
        narrated = projection("the projection after the response")
        owner_context.__exit__(None, None, None)
        steps.append({"name": "a reopen", "kind": "reopen", "command": None, "outcome": None})
        owner_context = AuthorityOwner.open(database, OWNER, disconnect_grace_seconds=1)
        owner = owner_context.__enter__()
        reopened = projection("the projection after the reopen")
        assert reopened == narrated, "the reopened projection is the narrated one"
        owner_context.__exit__(None, None, None)
        (OUT / "final.sqlite3.gz").write_bytes(gzip.compress(checkpoint(database), mtime=0))
    record_json = {"python": sys.version.split()[0], "owner_id": OWNER, "steps": steps}
    (OUT / "runs.json").write_bytes((json.dumps(record_json, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))
    for step in steps:
        print(step["kind"], step["name"], json.dumps(step["outcome"])[:120])


if __name__ == "__main__":
    main()
