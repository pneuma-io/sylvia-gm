"""Saving a reviewed campaign-local Derived Plan as a reusable sibling through Python's owner
dispatch (lane 1 test audit, `docs/rust-port/test-audit/lane-1.md`, gap W2:
`tests/test_guided_campaign_draft.py`'s
`test_reviewed_guided_subflow_can_save_a_reusable_plan_without_rebinding_draft`).

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-owner/tests/vectors/generate_audit_derived_plan_save.py

The base is that test's state, made as it makes it: a guided draft answered through its
boundaries, a customization subflow whose child holds the publish and completion evidence, the
campaign-local Plan files (the bundled Rift Plan with a player's private customization brief), and
the subflow used. A Builder turn cannot run in an unbound draft, so the test writes these
directly, and so does this; the Rust test makes the same state through the same calls (the
identities are deterministic), so no database is kept, only the two Plan files' SHA-256. Then
`save_reusable_campaign_plan` through `_dispatch` four ways: refused at a stale revision, saved,
its exact repeat, and refused for a missing title. Each answer, whether the draft's snapshot is
unchanged, and every saved library file (path and SHA-256) are recorded. Reference tooling only.
"""

from __future__ import annotations

import hashlib
import json
import shutil
import sqlite3
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[2]
sys.path.insert(0, str(REPOSITORY / "src"))
sys.path.insert(0, str(REPOSITORY))

from sylvia_gm.application.authority import AuthorityOwner  # noqa: E402
from sylvia_gm.application.bundled_packages import bundled_rift_campaign_plan  # noqa: E402
from sylvia_gm.domain.package_library import canonical_json_bytes  # noqa: E402
from sylvia_gm.domain.session import SessionMessageKind  # noqa: E402
from sylvia_gm.interfaces.owner_process import _dispatch  # noqa: E402

OUT = HERE / "audit_derived_plan_save"
OWNER = "owner-guided-save-reusable"
DATABASE = "guided-save-reusable.sqlite3"
ANSWERS = (
    ("ruleset", "D&D 5e SRD 5.2.1", {"candidate_id": "sylvia.srd-lite.bg3"}),
    ("setting", "Severed Lands", {"setting_id": "pneuma.severed-lands"}),
    ("plan", "The Rift Awakening", {"plan_id": "the-rift-awakening"}),
    ("name", "Derived Rift", {"display_name": "Derived Rift"}),
    ("participants", "Mara; 0 companions", {"archetype_id": "mara", "companion_ids": []}),
    ("boundaries_preferences", "Boundaries: None; Preferences: More mystery",
     {"boundaries": "", "preferences": "More mystery"}),
)


def checkpoint(database: Path) -> None:
    connection = sqlite3.connect(database)
    connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    connection.close()


def seed(storage: Path) -> dict[str, object]:
    with AuthorityOwner.open(storage / DATABASE, OWNER) as owner:
        draft = owner.create_guided_campaign_draft(
            operation_id="create-guided-save-reusable", display_name="Derived Rift",
            builder_session_id="session-guided-save-reusable", builder_provider_id="test.provider",
            builder_model_id="test.model")
        revision = 0
        for ordinal, (step, visible, answer) in enumerate(ANSWERS):
            revision = owner.advance_guided_campaign_draft(
                operation_id=f"guided-save-answer-{ordinal}", campaign_id=draft.campaign_id,
                builder_session_id=draft.builder_session_id, expected_construction_revision=revision,
                current_step=step, visible_answer=visible, answer=answer).construction_revision
        subflow = owner.start_guided_creation_subflow(
            operation_id="guided-save-customize", campaign_id=draft.campaign_id,
            parent_session_id=draft.builder_session_id, expected_construction_revision=revision,
            purpose="campaign_customization", visible_answer="Add more mystery",
            child_session_id="session-guided-save-customize")
        source = bundled_rift_campaign_plan()
        campaign_root = storage / "campaigns" / draft.campaign_id
        campaign_root.mkdir(parents=True, exist_ok=True)
        (campaign_root / "campaign-plan.json").write_bytes(canonical_json_bytes(source.payload))
        (campaign_root / "campaign-plan.md").write_bytes(
            (source.readable_markdown + "\n\n## Player customization brief\n\nMira's private mystery.\n").encode("utf-8"))
        owner.append_agent_message(
            session_id=subflow.child_session_id, message_id="guided-save-plan-ready", kind=SessionMessageKind.EVIDENCE,
            content={"tool_name": "publish_campaign_plan",
                     "result": {"success": True, "status": "ready", "artifact_id": "derived"}})
        owner.append_agent_message(
            session_id=subflow.child_session_id, message_id="guided-save-semantic-ready",
            kind=SessionMessageKind.EVIDENCE,
            content={"tool_name": "complete_creation_subflow",
                     "result": {"success": True, "status": "ready", "summary": "The mystery-focused Plan is ready.",
                                "boundary_conflicts": []}})
        returned = owner.return_guided_creation_subflow(
            operation_id="guided-save-use-customize", campaign_id=draft.campaign_id,
            parent_session_id=draft.builder_session_id, child_session_id=subflow.child_session_id,
            expected_construction_revision=subflow.construction_revision, use_result=True)
    checkpoint(storage / DATABASE)
    return {"campaign_id": draft.campaign_id, "builder_session_id": draft.builder_session_id,
            "revision": returned.construction_revision}


def files(root: Path) -> list[list[str]]:
    return [[path.relative_to(root).as_posix(), hashlib.sha256(path.read_bytes()).hexdigest()]
            for path in sorted(root.rglob("*")) if path.is_file()]


def main() -> None:
    if OUT.exists():
        shutil.rmtree(OUT)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        storage = Path(scratch) / "storage"
        storage.mkdir()
        facts = seed(storage)
        OUT.mkdir(parents=True)
        plan_files = files(storage / "campaigns")
        params = {"operation_id": "save-guided-derived-sibling", "campaign_id": facts["campaign_id"],
                  "builder_session_id": facts["builder_session_id"],
                  "expected_construction_revision": facts["revision"], "title": "Reusable Mystery Rift"}
        calls = [{**params, "expected_construction_revision": facts["revision"] + 1}, params, params,
                 {key: value for key, value in params.items() if key != "title"}]
        runs = []
        with AuthorityOwner.open(storage / DATABASE, OWNER) as owner:
            before = owner.snapshot(facts["campaign_id"])
            for call in calls:
                try:
                    outcome = {"ok": _dispatch(object(), "save_reusable_campaign_plan", call, application_owner=owner,
                                               owner_id=OWNER, provider_resolver=None, model_choices=lambda: (),
                                               session_loop=object(), storage_root=storage)}
                except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
                    outcome = {"error": type(error).__name__, "code": getattr(error, "code", None),
                               "message": str(error)}
                runs.append({"params": call, "outcome": json.loads(json.dumps(outcome, default=str))})
            unchanged = owner.snapshot(facts["campaign_id"]) == before
        library = files(storage / "campaign-plans")
        private = any(b"private mystery" in path.read_bytes() for path in (storage / "campaign-plans").rglob("*")
                      if path.is_file())
    record = {"python": sys.version.split()[0], "owner_id": OWNER, "database": DATABASE, **facts,
              "plan_files": plan_files, "runs": runs, "draft_unchanged": unchanged, "library_files": library, "private_in_library": private}
    (OUT / "audit_derived_plan_save.json").write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode())
    print(json.dumps({k: v for k, v in record.items() if k not in ("runs", "library_files")}),
          [run["outcome"].get("error") or "ok" for run in runs], len(library))


if __name__ == "__main__":
    main()
