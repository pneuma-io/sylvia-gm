"""The Campaign Interview's Creation Subflow through Python's owner:
`start_guided_creation_subflow` and `return_guided_creation_subflow`.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_creation_subflow_runs.py

Each scenario's base (`creation_subflow/<scenario>/base.sqlite3.gz`) is a guided draft from
`tests/test_guided_campaign_draft.py`'s subflow test or `tests/test_interview_navigation.py`'s
answered Interview:
- `setting`: a draft with its Ruleset answered. A Setting subflow opened, its exact retry, a
  conflicting retry, a second subflow and an answer while it is active (refused); returns that
  use it before the Builder marked it complete, with a blocked receipt, and with a hard Boundary
  conflict (refused); the Setting result and the ready receipt; the return that uses it, its exact
  retry, a conflicting retry and a stale one; then a changed Ruleset answer, which detaches it;
- `without`: a new draft's Ruleset subflow returned without using it;
- `characters`: the answered Interview at `participants`. A player character subflow whose
  result is not a participant (refused), then one used (its archetype); a companion subflow used
  (added to the companions);
- `invalid`: the owner's refusals: an unsupported purpose, a negative revision, a blank label,
  an empty identity, another campaign's parent, a missing trigger answer, an adaptive
  interpretation without its trigger, a customization away from its steps, and an invalid return;
- `customization`: a customization at `participants` (refused) and a return whose child is not
  the active one (refused).

Each step records its answer or failure; `final.sqlite3.gz` is each database after its steps.
Reference tooling only.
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

from sylvia_gm.application.authority import AuthorityOwner  # noqa: E402
from sylvia_gm.domain.session import SessionMessageKind  # noqa: E402
from tests.test_interview_navigation import answered_interview  # noqa: E402

OUT = HERE / "creation_subflow"
OWNER = "owner-guided-subflow"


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


def drafted(owner: AuthorityOwner, *, answered: bool) -> dict[str, str]:
    draft = owner.create_guided_campaign_draft(
        operation_id="create-guided-subflow-1", display_name="Subflow Draft",
        builder_session_id="session-guided-subflow-parent", builder_provider_id="test.provider",
        builder_model_id="test.model",
    )
    if answered:
        owner.advance_guided_campaign_draft(
            operation_id="answer-guided-subflow-ruleset", campaign_id=draft.campaign_id,
            builder_session_id=draft.builder_session_id, expected_construction_revision=0,
            current_step="ruleset", visible_answer="No Ruleset — narrative play",
            answer={"candidate_id": "example.interview-questions"},
        )
    return {"campaign": draft.campaign_id, "parent": draft.builder_session_id}


def interview(owner: AuthorityOwner) -> dict[str, str]:
    draft = answered_interview(owner)
    return {"campaign": draft.campaign_id, "parent": draft.builder_session_id}


def start(operation: str, purpose: str, revision: int, child: str, **overrides: object) -> dict[str, object]:
    return {"op": "start", "operation_id": operation, "purpose": purpose, "expected_construction_revision": revision,
            "visible_answer": f"Create New {purpose}", "child_session_id": child, "trigger_message_id": None,
            **overrides}


def back(operation: str, child: str, revision: int, use: bool, **overrides: object) -> dict[str, object]:
    return {"op": "return", "operation_id": operation, "child_session_id": child,
            "expected_construction_revision": revision, "use_result": use, **overrides}


def evidence(session: str, message: str, content: dict[str, object]) -> dict[str, object]:
    return {"op": "append", "session_id": session, "message_id": message, "kind": "evidence", "content": content}


def receipt(status: str, conflicts: list[object] | None = None) -> dict[str, object]:
    return {"tool_name": "complete_creation_subflow",
            "result": {"success": True, "status": status, "summary": "Synthetic.", "boundary_conflicts": conflicts or []}}


CHILD = "session-guided-subflow-child"
SCENARIOS: dict[str, tuple[Callable[[AuthorityOwner], dict[str, str]], list[dict[str, object]]]] = {
    "setting": (lambda owner: drafted(owner, answered=True), [
        start("open-setting", "setting", 1, CHILD, visible_answer="Create New Campaign Setting"),
        start("open-setting", "setting", 1, CHILD, visible_answer="Create New Campaign Setting"),
        start("open-setting", "plan", 1, CHILD),
        start("open-second", "setting", 2, "session-second"),
        {"op": "advance", "operation_id": "reselect-while-active", "expected_construction_revision": 2,
         "current_step": "ruleset", "visible_answer": "A different Ruleset", "answer": {"candidate_id": "different-ruleset"}},
        back("use-too-early", CHILD, 2, True),
        evidence(CHILD, "setting-blocked", receipt("blocked")),
        back("use-blocked", CHILD, 2, True),
        evidence(CHILD, "setting-conflict", receipt("ready", ["A hard Boundary"])),
        back("use-conflict", CHILD, 2, True),
        evidence(CHILD, "setting-file-ready",
                 {"tool_name": "write_file", "result": {"success": True, "status": "completed", "path": "setting.json"}}),
        evidence(CHILD, "setting-semantic-ready", receipt("ready")),
        back("use-setting", CHILD, 2, True),
        back("use-setting", CHILD, 2, True),
        back("use-setting", CHILD, 2, False),
        back("use-stale", CHILD, 2, True),
        {"op": "advance", "operation_id": "reselect-after-return", "expected_construction_revision": 3,
         "current_step": "ruleset", "visible_answer": "A different Ruleset", "answer": {"candidate_id": "different-ruleset"}},
    ]),
    "without": (lambda owner: drafted(owner, answered=False), [
        start("open-ruleset", "ruleset", 0, "session-ruleset-child"),
        back("return-ruleset", "session-ruleset-child", 1, False),
        back("return-ruleset", "session-ruleset-child", 1, False),
    ]),
    "characters": (interview, [
        start("open-hero", "player_character", 4, "session-hero"),
        evidence("session-hero", "hero-artifact",
                 {"tool_name": "publish_participant_artifact", "result": {"success": True, "id": "hero"}}),
        evidence("session-hero", "hero-ready", receipt("ready")),
        back("use-hero-invalid", "session-hero", 5, True),
        evidence("session-hero", "hero-artifact-2",
                 {"tool_name": "publish_participant_artifact", "result": {"success": True, "id": "participant-hero"}}),
        back("use-hero", "session-hero", 5, True),
        start("open-companion", "companion", 6, "session-companion"),
        evidence("session-companion", "companion-artifact",
                 {"tool_name": "publish_participant_artifact", "result": {"success": True, "id": "participant-ally"}}),
        evidence("session-companion", "companion-ready", receipt("ready")),
        back("use-companion", "session-companion", 7, True),
    ]),
    "invalid": (lambda owner: drafted(owner, answered=True), [
        start("bad-purpose", "spaceship", 1, CHILD),
        start("bad-revision", "setting", -1, CHILD),
        start("bad-label", "setting", 1, CHILD, visible_answer="   "),
        start("", "setting", 1, CHILD),
        start("other-parent", "setting", 1, CHILD, parent_session_id="nobody-here"),
        start("missing-trigger", "setting", 1, CHILD, trigger_message_id="message-missing"),
        start("adaptive", "adaptive_interpretation", 1, CHILD),
        start("customize-early", "campaign_customization", 1, CHILD),
        back("", CHILD, 1, True),
        back("bad-return-revision", CHILD, -1, True),
        back("nothing-active", CHILD, 1, True),
    ]),
    "customization": (interview, [
        start("customize", "campaign_customization", 4, "session-custom"),
        start("open-hero", "player_character", 4, "session-hero"),
        back("wrong-child", "session-other", 5, True),
    ]),
}


def run(owner: AuthorityOwner, step: dict[str, object], ids: dict[str, str]) -> dict[str, object]:
    try:
        if step["op"] == "start":
            result = owner.start_guided_creation_subflow(
                operation_id=step["operation_id"], campaign_id=ids["campaign"],
                parent_session_id=step.get("parent_session_id", ids["parent"]),
                expected_construction_revision=step["expected_construction_revision"], purpose=step["purpose"],
                visible_answer=step["visible_answer"], child_session_id=step["child_session_id"],
                trigger_message_id=step["trigger_message_id"],
            )
        elif step["op"] == "return":
            result = owner.return_guided_creation_subflow(
                operation_id=step["operation_id"], campaign_id=ids["campaign"], parent_session_id=ids["parent"],
                child_session_id=step["child_session_id"],
                expected_construction_revision=step["expected_construction_revision"], use_result=step["use_result"],
            )
        elif step["op"] == "append":
            owner.append_agent_message(session_id=step["session_id"], message_id=step["message_id"],
                                       kind=SessionMessageKind(step["kind"]), content=step["content"])
            return {"ok": None}
        else:
            result = owner.advance_guided_campaign_draft(
                operation_id=step["operation_id"], campaign_id=ids["campaign"], builder_session_id=ids["parent"],
                expected_construction_revision=step["expected_construction_revision"],
                current_step=step["current_step"], visible_answer=step["visible_answer"], answer=step["answer"],
            )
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
    for name, (setup, steps) in SCENARIOS.items():
        folder = OUT / name
        folder.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
            database = Path(scratch) / "authority.sqlite3"
            with AuthorityOwner.open(database, OWNER) as owner:
                ids = setup(owner)
            checkpoint(database)
            (folder / "base.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
            with AuthorityOwner.open(database, OWNER) as owner:
                runs = [{"step": step, "outcome": run(owner, step, ids)} for step in steps]
            checkpoint(database)
            (folder / "final.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
        scenarios.append({"name": name, "campaign_id": ids["campaign"], "parent_session_id": ids["parent"], "runs": runs})
    record = {"python": sys.version.split()[0], "owner_id": OWNER, "scenarios": scenarios}
    (OUT / "creation_subflow_runs.json").write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
