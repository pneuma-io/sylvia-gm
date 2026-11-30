"""Plan admission against a Ruleset's required state (lane 1 test audit, P7;
`docs/rust-port/test-audit/lane-1.md`), beside `generate_construction_handoff_runs.py`, whose
`run`, `checkpoint` and seeded identities this reuses; its own steps and files stay as they are.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_audit_plan_required_state_runs.py

`tests/test_srd_advancement.py::test_plan_admission_enforces_the_retained_required_policy`: an
SRD Lite campaign written by its Builder (the test's own `create`), with a Builder session and
one evidence record, is the base (`audit_plan_required_state/base.sqlite3.gz`). The steps admit a
Plan without the Ruleset's required starting state (refused, `plan_required_state_invalid`), then
one carrying the campaign's own state (admitted), then that admission again. Each step records its
answer or failure; `final.sqlite3.gz` is the database afterwards. `tests/audit_plan_required_state.rs`
replays them. Reference tooling only.
"""

from __future__ import annotations

import gzip
import hashlib
import json
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path[:0] = [str(ROOT / "src"), str(ROOT), str(HERE)]

import generate_construction_handoff_runs as handoff  # noqa: E402  (seeds the owner's identities)
from sylvia_gm.application.authority import AuthorityOwner  # noqa: E402
from sylvia_gm.domain.authority import WriterRole  # noqa: E402
from sylvia_gm.domain.package_library import canonical_json_bytes  # noqa: E402
from tests.test_srd_advancement import PACKAGE_ID, create  # noqa: E402

OUT = HERE / "audit_plan_required_state"
OWNER = "audit-plan-required-state"
SESSION = "builder"


def admit(plan_id: str, content: dict) -> dict:
    return {"op": "admit", "plan_id": plan_id, "campaign": "lite", "session": SESSION, "expected_revision": 0,
            "lock": None, "content": content,
            "content_sha256": hashlib.sha256(canonical_json_bytes(content)).hexdigest(), "provenance": ["evidence"]}


def main() -> None:
    OUT.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        database = Path(scratch) / "authority.sqlite3"
        with AuthorityOwner.open(database, OWNER) as owner:
            create(owner, writer=WriterRole.BUILDER)
            owner.create_agent_session(campaign_id="advancement", role=WriterRole.BUILDER, provider_id="synthetic",
                                       model_id="synthetic", session_id=SESSION,
                                       selected_skill="BUILD CAMPAIGN PLAN")
            owner.record_builder_evidence(session_id=SESSION, evidence_id="evidence", source_kind="user_provided",
                                          content_sha256=hashlib.sha256(b"synthetic plan").hexdigest(),
                                          source_locator=None, safe_excerpt="Synthetic Plan policy.",
                                          claims=("policy",))
            campaigns = {"lite": {"campaign_id": "advancement",
                                  "lock_id": owner.current_package_lock("advancement").lock_id}}
            state = owner.snapshot("advancement").state[f"{PACKAGE_ID}.state"]
        (OUT / "base.sqlite3.gz").write_bytes(gzip.compress(handoff.checkpoint(database), mtime=0))
        complete = {"campaign_plan": {"initial_state": {"mechanics": [
            {"namespace": PACKAGE_ID, "key": "state", "value": json.loads(canonical_json_bytes(state))}]}}}
        steps = [admit("missing", {"campaign_plan": {"initial_state": {"mechanics": []}}}),
                 admit("complete", complete), admit("complete", complete)]
        with AuthorityOwner.open(database, OWNER) as owner:
            runs = [{"step": step, "outcome": handoff.run(owner, step, campaigns)} for step in steps]
        (OUT / "final.sqlite3.gz").write_bytes(gzip.compress(handoff.checkpoint(database), mtime=0))
    assert runs[0]["outcome"].get("code") == "plan_required_state_invalid", runs[0]
    assert "ok" in runs[1]["outcome"] and runs[2]["outcome"] == runs[1]["outcome"], runs[1:]
    record = {"python": sys.version.split()[0], "owner_id": OWNER, "campaigns": campaigns, "runs": runs}
    (OUT / "runs.json").write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
