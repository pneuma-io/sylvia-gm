"""The Campaign Interview's navigation and its independent Builder launch through Python's owner:
`navigate_guided_campaign_draft` and `start_interview_builder_chat`.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_interview_navigation_runs.py

Each scenario's base (`interview_navigation/<scenario>/base.sqlite3.gz`) is
`tests/test_interview_navigation.py`'s answered Interview (a guided draft with its Ruleset,
Setting, Plan and name answered, so it waits at `participants`):
- `navigation`: back to `name` and `plan`, the exact retry, a conflicting retry, a stale
  request, forward and unknown steps, an invalid identity and revision; a Builder launch for a
  new Plan and its exact retry, a conflicting retry, another launch into the same chat, a stale
  launch, an unsupported purpose, a trigger, a blank label and an invalid identity; then back to
  `name` and forward to `participants` again;
- `characters`: a Plan launch at `participants` without the selected Plan's reference (refused);
- `changed`: back to `ruleset`, a changed Ruleset answer, and navigation to the detached later
  answers (refused), then to the re-asked `setting` question (the latest of its two);
- `target_identity`: a participants answer with a `target_identity`, saved whole.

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
from tests.test_interview_navigation import answered_interview  # noqa: E402

OUT = HERE / "interview_navigation"
OWNER = "navigation"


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


def back(target: str, revision: int, **overrides: object) -> dict[str, object]:
    return {"op": "navigate", "operation_id": f"navigate-{target}-{revision}", "target_step": target,
            "expected_construction_revision": revision, **overrides}


def launch(operation: str, purpose: str, revision: int, **overrides: object) -> dict[str, object]:
    return {"op": "launch", "operation_id": operation, "purpose": purpose, "expected_construction_revision": revision,
            "visible_answer": "Create New Campaign Plan", "child_session_id": f"{operation}-chat", **overrides}


SCENARIOS: dict[str, list[dict[str, object]]] = {
    "navigation": [
        back("name", 4),
        back("plan", 5),
        back("plan", 5),
        back("plan", 5, target_step="ruleset"),
        back("setting", 4),
        back("review", 6),
        back("ruleset_contribution", 6),
        back("unknown", 6),
        back("name", 6, operation_id=""),
        back("name", -1),
        launch("create-plan", "plan", 6),
        launch("create-plan", "plan", 6),
        launch("create-plan", "plan", 6, visible_answer="Another label"),
        launch("again", "plan", 6, child_session_id="create-plan-chat"),
        launch("stale-launch", "plan", 4),
        launch("customize", "campaign_customization", 6),
        launch("triggered", "plan", 6, trigger_message_id="message-x"),
        launch("blank", "plan", 6, visible_answer="   "),
        launch("bad", "plan", 6, operation_id=""),
        back("name", 6),
        back("participants", 7),
    ],
    "characters": [
        launch("complete-characters", "plan", 4),
        # Python test audit (lane 4, `test_saved_builder_sessions.py`): Character chats launched
        # at `participants`, two of each purpose, each seeded with the campaign's selections.
        *(launch(f"launch-{purpose}-{index}", purpose, 4,
                 visible_answer="New Character" if purpose == "player_character" else "New Companion",
                 child_session_id=f"{purpose}-chat-{index}")
          for purpose in ("player_character", "companion") for index in range(2)),
    ],
    "changed": [
        back("ruleset", 4),
        {"op": "advance", "operation_id": "change-ruleset", "expected_construction_revision": 5,
         "current_step": "ruleset", "visible_answer": "Different Ruleset",
         "answer": {"candidate_id": "different-ruleset"}},
        back("name", 6),
        back("setting", 6),
    ],
    # `test_interview_target_identity_survives_owner_restart`: the participants answer is saved
    # whole, its `target_identity` included.
    "target_identity": [
        {"op": "advance", "operation_id": "save-party-target", "expected_construction_revision": 4,
         "current_step": "participants", "visible_answer": "Synthetic party",
         "answer": {"archetype_id": "pc", "companion_ids": [], "target_identity": {
             "plan_id": "synthetic-plan", "plan_sha256": "a" * 64,
             "ruleset": {"id": "rules", "version": "1", "content_sha256": "b" * 64},
             "setting": {"id": "setting", "version": "1", "content_sha256": "c" * 64}}}},
    ],
}


def run(owner: AuthorityOwner, step: dict[str, object], draft: object) -> dict[str, object]:
    base = {"campaign_id": draft.campaign_id}  # type: ignore[attr-defined]
    try:
        if step["op"] == "navigate":
            result = owner.navigate_guided_campaign_draft(
                **base, builder_session_id=draft.builder_session_id,  # type: ignore[attr-defined]
                operation_id=step["operation_id"], target_step=step["target_step"],
                expected_construction_revision=step["expected_construction_revision"],
            )
        elif step["op"] == "launch":
            result = owner.start_interview_builder_chat(
                **base, parent_session_id=draft.builder_session_id,  # type: ignore[attr-defined]
                operation_id=step["operation_id"], purpose=step["purpose"],
                expected_construction_revision=step["expected_construction_revision"],
                visible_answer=step["visible_answer"], child_session_id=step["child_session_id"],
                trigger_message_id=step.get("trigger_message_id"),
            )
        else:
            result = owner.advance_guided_campaign_draft(
                **base, builder_session_id=draft.builder_session_id,  # type: ignore[attr-defined]
                operation_id=step["operation_id"],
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
    for name, steps in SCENARIOS.items():
        folder = OUT / name
        folder.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
            database = Path(scratch) / "authority.sqlite3"
            with AuthorityOwner.open(database, OWNER) as owner:
                draft = answered_interview(owner)
            checkpoint(database)
            (folder / "base.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
            with AuthorityOwner.open(database, OWNER) as owner:
                runs = [{"step": step, "outcome": run(owner, step, draft)} for step in steps]
            checkpoint(database)
            (folder / "final.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
        scenarios.append({"name": name, "campaign_id": draft.campaign_id,
                          "builder_session_id": draft.builder_session_id, "runs": runs})
    record = {"python": sys.version.split()[0], "owner_id": OWNER, "scenarios": scenarios}
    (OUT / "interview_navigation_runs.json").write_bytes(
        (json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
