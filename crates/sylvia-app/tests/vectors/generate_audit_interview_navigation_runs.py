"""A Plan-completion launch with saved references through Python's owner (lane 1 test audit,
`docs/rust-port/test-audit/lane-1.md`, gap A: `tests/test_builder_references.py`), beside
`generate_interview_navigation_runs.py`, whose helpers this reuses; its own scenarios and files
stay as they are.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_audit_interview_navigation_runs.py

One scenario, `completion`, on `open_character_interview`'s Interview over the shipped Riichi
Ruleset, its Setting and `riichi-quick-test` with its match-format contribution (rather than SRD
Lite's `rift-awakening`, whose installed archive would make the base about 10 MB; the launch does
not depend on the Ruleset): a Plan-completion launch at `participants` whose captured references
lack the Plan (refused), then with the captured references (an independent chat holding them),
and its exact retry; then the parent goes back to `ruleset` and answers "No Ruleset"
(`test_bundled_sources_remain_exact_after_reselection_and_restart`), which leaves the child chat
and its saved references as they were (the final rows). The references are
`capture_launch_references` on the Interview, recorded in the step.

`audit_interview_navigation/completion/{base,final}.sqlite3.gz` hold the databases. Reference
tooling only.
"""

from __future__ import annotations

import gzip
import json
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import generate_interview_navigation_runs as base  # noqa: E402  (import paths)

from sylvia_gm.application.authority import AuthorityOwner  # noqa: E402
from sylvia_gm.application.builder_references import capture_launch_references  # noqa: E402
from sylvia_gm.interfaces.owner_process import _campaign_creation_catalog  # noqa: E402

OUT = HERE / "audit_interview_navigation"
LABEL = "Complete required characters in Plan"
STEPS = [
    base.launch("missing-plan-completion", "plan", 5, visible_answer=LABEL, child_session_id="must-not-open",
                references="without plan"),
    base.launch("complete-required", "plan", 5, visible_answer=LABEL, child_session_id="required-character-builder",
                references="captured"),
    base.launch("complete-required", "plan", 5, visible_answer=LABEL, child_session_id="required-character-builder",
                references="captured"),
    base.back("ruleset", 5),
    {"op": "advance", "operation_id": "choose-other-ruleset", "expected_construction_revision": 6,
     "current_step": "ruleset", "visible_answer": "No Ruleset", "answer": {"candidate_id": None}},
]


def completion_interview(owner: AuthorityOwner):
    """`test_party_step_can_open_an_independent_plan_completion_with_saved_sources`' Interview
    (`open_character_interview`), on the shipped Riichi content, which also asks its Plan's
    match-format contribution."""
    draft = owner.create_guided_campaign_draft(
        operation_id="draft-references", display_name="Source context", builder_session_id="source-interview",
        builder_provider_id="test", builder_model_id="test",
    )
    for revision, (step, value) in enumerate((
        ("ruleset", {"candidate_id": "pneuma.riichi-mahjong"}),
        ("setting", {"setting_id": "pneuma.riichi-club"}),
        ("plan", {"plan_id": "riichi-quick-test"}),
        ("plan_contribution", {"contribution_id": "riichi-quick-test-format", "answers": {"match_format": "east_only"}}),
        ("name", {"display_name": "Source context"}),
    )):
        owner.advance_guided_campaign_draft(
            operation_id=f"choose-{step}", campaign_id=draft.campaign_id,
            builder_session_id=draft.builder_session_id, expected_construction_revision=revision,
            current_step=step, visible_answer=step, answer=value,
        )
    return draft


def run(owner: AuthorityOwner, step: dict[str, object], draft: object) -> dict[str, object]:
    """`generate_interview_navigation_runs.run`, a launch passing the step's references."""
    if step["op"] != "launch":
        return base.run(owner, step, draft)
    try:
        result = owner.start_interview_builder_chat(
            campaign_id=draft.campaign_id, parent_session_id=draft.builder_session_id,  # type: ignore[attr-defined]
            operation_id=step["operation_id"], purpose=step["purpose"],
            expected_construction_revision=step["expected_construction_revision"],
            visible_answer=step["visible_answer"], child_session_id=step["child_session_id"],
            trigger_message_id=step.get("trigger_message_id"), references=step.get("references"),
        )
    except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
        return {"error": type(error).__name__, "code": getattr(error, "code", None), "message": str(error)}
    return {"ok": base.plain(result)}


def main() -> None:
    folder = OUT / "completion"
    folder.mkdir(parents=True, exist_ok=True)
    steps = [dict(step) for step in STEPS]
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        database = Path(scratch) / "authority.sqlite3"
        with AuthorityOwner.open(database, base.OWNER) as owner:
            draft = completion_interview(owner)
            storage = Path(scratch) / "storage"
            storage.mkdir()
            captured = base.plain(capture_launch_references(
                owner, storage, owner.session_context(draft.builder_session_id), _campaign_creation_catalog(storage, owner)))
            for step in (item for item in steps if "references" in item):
                step["references"] = {"captured": captured, "without plan": {**captured, "plan": None}}[step["references"]]
        base.checkpoint(database)
        (folder / "base.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
        with AuthorityOwner.open(database, base.OWNER) as owner:
            runs = [{"step": step, "outcome": run(owner, step, draft)} for step in steps]
        base.checkpoint(database)
        (folder / "final.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
    record = {"python": sys.version.split()[0], "owner_id": base.OWNER, "scenarios": [
        {"name": "completion", "campaign_id": draft.campaign_id, "builder_session_id": draft.builder_session_id,
         "runs": runs}]}
    (OUT / "audit_interview_navigation_runs.json").write_bytes(
        (json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
