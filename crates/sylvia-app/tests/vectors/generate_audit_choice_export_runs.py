"""A pending two-choice sequence across a reopen, or across export and recovery (lane 1 test
audit, P5; `docs/rust-port/test-audit/lane-1.md`), beside `generate_choice_resolution_runs.py`,
whose `plain` this reuses; its own steps and files stay as they are.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_audit_choice_export_runs.py

`tests/test_runtime_choice_sequences.py::test_two_choices_reopen_retry_and_commit_once`, both
variants: the F3 clockwork package whose `advance` asks a second choice after the first
(`separate`: confirm-response; `repeated`: signal-response again). From the base (the test's own
`_create`), the steps are the test's: the action awaiting its first choice, the first answer
awaiting the second, its replay, two conflicting answers, the action's replay; then a reopen
(`separate`), or an export and a recovery into a fresh database (`repeated`); then the action's
and the first answer's replays, the second answer committing, a reopen, and every replay again.
Each step records its answer or failure (the generator's `plain`); export and recovery record
only success. `<variant>/base.sqlite3.gz` and `<variant>/final.sqlite3.gz` are the databases
before and after. `tests/audit_choice_export.rs` runs the same steps with Rust's own export and
recovery. Reference tooling only.
"""

from __future__ import annotations

import gzip
import json
import sqlite3
import sys
import tempfile
from dataclasses import replace
from pathlib import Path

import yaml

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path[:0] = [str(ROOT / "src"), str(ROOT), str(HERE)]

import generate_choice_resolution_runs as choices  # noqa: E402
from sylvia_gm.application.authority import AuthorityOwner, ResolveMechanicsChoiceCommand  # noqa: E402
from tests.test_alpha_f3_package_execution import _archive, _choice_runtime_yaml, _command, _create  # noqa: E402

OUT = HERE / "audit_choice_export"
OWNER = "owner-runtime"


def runtime(repeated: bool) -> bytes:
    raw = yaml.safe_load(_choice_runtime_yaml())
    raw["tools"]["advance"]["effects"].extend([
        {"request_choice": {"choice_id": "confirm-response",
                            "prompt": "Signal {_signal.total}: confirm the response?",
                            "options": [{"id": "yes", "label": "Confirm"}, {"id": "no", "label": "Decline"}]},
         "store_as": "_confirmation"},
        {"condition": "_confirmation == 'yes'", "on_true": [{"increment": {"field": "state.counter", "amount": 10}}]},
    ])
    if repeated:
        raw["tools"]["advance"]["effects"][3]["request_choice"] = raw["tools"]["advance"]["effects"][1]["request_choice"]
        raw["tools"]["advance"]["effects"][4]["condition"] = "_confirmation == 'ground'"
    return yaml.safe_dump(raw, sort_keys=False).encode()


def checkpoint(database: Path) -> bytes:
    connection = sqlite3.connect(database)
    connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    connection.close()
    return database.read_bytes()


def run_variant(name: str, repeated: bool, scratch: Path) -> dict:
    folder = OUT / name
    folder.mkdir(parents=True, exist_ok=True)
    database = scratch / f"{name}.sqlite3"
    with AuthorityOwner.open(database, OWNER) as owner:
        _create(owner, _archive(runtime_bytes=runtime(repeated)))
    (folder / "base.sqlite3.gz").write_bytes(gzip.compress(checkpoint(database), mtime=0))

    action = _command(revision=0, suffix="sequence", steps=3)
    action_json = {"campaign_id": action.campaign_id, "action_id": action.action_id,
                   "idempotency_key": action.idempotency_key, "owner_id": action.owner_id, "writer": "dm",
                   "expected_revision": 0, "turn_id": action.turn_id, "package_id": action.package_id,
                   "tool_name": action.tool_name, "parameters": dict(action.parameters)}
    first = ResolveMechanicsChoiceCommand(campaign_id="campaign-runtime", action_id=action.action_id,
                                          resolution_id="answer-first", owner_id=OWNER, expected_revision=0,
                                          choice_id="signal-response", option_id="ground")
    second = replace(first, resolution_id="answer-second", choice_id="confirm-response", option_id="yes",
                     choice_sequence=1)
    if repeated:
        second = replace(second, choice_id="signal-response", option_id="ground")

    def answer(command: ResolveMechanicsChoiceCommand) -> dict:
        return {"campaign_id": command.campaign_id, "action_id": command.action_id,
                "resolution_id": command.resolution_id, "owner_id": command.owner_id,
                "expected_revision": command.expected_revision, "choice_id": command.choice_id,
                "option_id": command.option_id, "session_id": None, "choice_sequence": command.choice_sequence}

    steps: list[dict] = []
    state = {"database": database, "owner": AuthorityOwner.open(database, OWNER)}
    owner = state["owner"].__enter__()

    def record(label: str, kind: str, command: dict | None, call) -> None:  # noqa: ANN001
        try:
            outcome: dict = {"ok": choices.plain(call())}
        except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
            outcome = {"error": type(error).__name__, "code": getattr(error, "code", None), "message": str(error)}
        steps.append({"name": label, "kind": kind, "command": command, "outcome": outcome})

    def act(label: str) -> None:
        record(label, "act", action_json, lambda: owner.execute_action(action))

    def resolve(label: str, command: ResolveMechanicsChoiceCommand) -> None:
        record(label, "resolve", answer(command), lambda: owner.resolve_mechanics_choice(command))

    def reopen(label: str) -> None:
        nonlocal owner
        state["owner"].__exit__(None, None, None)
        state["owner"] = AuthorityOwner.open(state["database"], OWNER)
        owner = state["owner"].__enter__()
        steps.append({"name": label, "kind": "reopen", "command": None, "outcome": None})

    act("the action awaiting its first choice")
    resolve("the first answer, awaiting the second", first)
    resolve("the first answer's replay", first)
    resolve("the first answer with another option", replace(first, option_id="echo"))
    resolve("the second answer at the first sequence", replace(second, choice_sequence=0))
    act("the action's replay while the second is pending")
    if repeated:
        target = scratch / f"{name}.sylvia-gm-campaign"
        owner.export_campaign(operation_id="export-second-choice", campaign_id="campaign-runtime", target=target)
        steps.append({"name": "the export", "kind": "export",
                      "command": {"operation_id": "export-second-choice", "campaign_id": "campaign-runtime"},
                      "outcome": {"ok": None}})
        state["owner"].__exit__(None, None, None)
        state["database"] = scratch / f"{name}-recovered.sqlite3"
        state["owner"] = AuthorityOwner.open(state["database"], OWNER)
        owner = state["owner"].__enter__()
        owner.recover_campaign(recovery_id="recover-second-choice", source=target)
        steps.append({"name": "the recovery into a fresh database", "kind": "recover",
                      "command": {"recovery_id": "recover-second-choice"}, "outcome": {"ok": None}})
    else:
        reopen("a reopen")
    act("the action's replay after it")
    resolve("the first answer's replay after it", first)
    resolve("the second answer committing", second)
    reopen("a reopen after the commit")
    resolve("the first answer's replay after the commit", first)
    resolve("the second answer's replay", second)
    act("the action's replay after the commit")
    state["owner"].__exit__(None, None, None)
    (folder / "final.sqlite3.gz").write_bytes(gzip.compress(checkpoint(state["database"]), mtime=0))
    outcomes = [step["outcome"] for step in steps]
    assert "AwaitingChoiceReceipt" == outcomes[1]["ok"]["__class__"] and outcomes[2] == outcomes[1], outcomes[:3]
    assert outcomes[3]["error"] == outcomes[4]["error"] == "IdempotencyConflict", outcomes[3:5]
    committed = next(item for step, item in zip(steps, outcomes) if step["name"] == "the second answer committing")
    assert committed["ok"]["status"] == "committed", committed
    return {"name": name, "steps": steps}


def main() -> None:
    OUT.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        variants = [run_variant("separate", False, Path(scratch)), run_variant("repeated", True, Path(scratch))]
    record = {"python": sys.version.split()[0], "owner_id": OWNER, "variants": variants}
    (OUT / "runs.json").write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
