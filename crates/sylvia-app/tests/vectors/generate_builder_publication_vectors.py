"""`AuthorityOwner.publish_builder_package_candidate` through Python's own owner.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-app/tests/vectors/generate_builder_publication_vectors.py

On `installed_base.py`'s committed seed, the setup makes one session for each check that an owner
can reach: an unknown session, a DM session, a child Builder session, a stopped Builder chat, and
an accepted standalone chat and campaign Builder session. Each case then publishes the Coin Ruleset
archive kept for `plan_snapshot_draft_vectors` under its own install identity, and the accepted
standalone one is replayed.

Not reached: a campaign Builder session always selects one of the three construction skills
(`BUILDER_SKILLS`), so the skill clause cannot refuse; and the campaign refusal needs an active
Builder session in a campaign that is not an active Builder campaign, which the store's integrity
check allows only for the Builder session kept after a Builder-to-DM handoff (archiving stops the
campaign's sessions, and `resume_agent_session` then refuses).

Recorded: the setup's changed rows (written back by the Rust test), each case's outcome (the
candidate, or the exception's class, message, code and diagnostics) and the run's changed rows.
Two runs give identical bytes; one file serves both platforms. Reference tooling only.
"""

from __future__ import annotations

import io
import json
import shutil
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[3]
sys.path.insert(0, str(REPOSITORY / "src"))
sys.path.insert(0, str(HERE))

from installed_base import changed_rows, checkpoint, seed_copy  # noqa: E402
from sylvia_gm.application.authority import AuthorityOwner, CampaignCreate  # noqa: E402
from sylvia_gm.domain.authority import PackageLock, WriterRole  # noqa: E402

OUT = HERE / "builder_publication"
ARCHIVE = HERE / "plan_snapshot_drafts" / "candidates" / "coin-rules.archive"
OWNER = "builder-publication-vectors"
PROVIDER = {"provider_id": "standin", "model_id": "standin/model"}


def failure(error: Exception) -> dict:
    return {"error": type(error).__name__, "message": str(error), "code": getattr(error, "code", None),
            "diagnostics": [item.as_payload() for item in getattr(error, "diagnostics", ())]}


def campaign(owner: AuthorityOwner, campaign_id: str, writer: WriterRole) -> None:
    owner.create_campaign(CampaignCreate(
        display_name=f"Publication {campaign_id}", writer=writer, package_lock=PackageLock(entries=()),
        turn_id=f"turn-{campaign_id}", campaign_id=campaign_id,
    ))


def setup(owner: AuthorityOwner) -> None:
    owner.create_builder_chat(**PROVIDER, session_id="session-standalone", display_name="Standalone")
    owner.create_builder_chat(**PROVIDER, session_id="session-stopped", display_name="Stopped")
    owner.stop_agent_session("session-stopped")
    campaign(owner, "campaign-builder", WriterRole.BUILDER)
    owner.create_agent_session(campaign_id="campaign-builder", role=WriterRole.BUILDER, **PROVIDER,
                               session_id="session-campaign-ruleset", selected_skill="BUILD RULESET")
    owner.create_builder_child_session(parent_session_id="session-campaign-ruleset", **PROVIDER,
                                       selected_skill="BUILD RULESET", scope=("mechanics",),
                                       session_id="session-child")
    campaign(owner, "campaign-dm", WriterRole.DM)
    owner.create_agent_session(campaign_id="campaign-dm", role=WriterRole.DM, **PROVIDER, session_id="session-dm")


CASES = [
    ("unknown session", "session-missing", "install-unknown"),
    ("DM session", "session-dm", "install-dm"),
    ("child Builder session", "session-child", "install-child"),
    ("stopped Builder chat", "session-stopped", "install-stopped"),
    ("standalone chat", "session-standalone", "install-standalone"),
    ("campaign Builder", "session-campaign-ruleset", "install-campaign"),
    ("standalone chat again", "session-standalone", "install-standalone"),
]


def main() -> None:
    archive = ARCHIVE.read_bytes()
    with tempfile.TemporaryDirectory() as scratch:
        root = Path(scratch)
        seed, base, database = root / "seed.sqlite3", root / "base.sqlite3", root / "run" / "authority.sqlite3"
        database.parent.mkdir()
        seed_copy(seed)
        shutil.copyfile(seed, database)
        with AuthorityOwner.open(database, OWNER) as owner:
            setup(owner)
        checkpoint(database)
        setup_rows = changed_rows(seed, database)
        shutil.copyfile(database, base)
        outcomes = []
        with AuthorityOwner.open(database, OWNER) as owner:
            for name, session_id, install_id in CASES:
                try:
                    candidate = owner.publish_builder_package_candidate(
                        builder_session_id=session_id, archive=io.BytesIO(archive), install_id=install_id)
                    result = {"ok": [candidate.candidate_id, candidate.install_id, candidate.status.value,
                                     candidate.closure_sha256]}
                except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
                    result = failure(error)
                outcomes.append({"name": name, "session_id": session_id, "install_id": install_id,
                                 "outcome": result})
        checkpoint(database)
        run_rows = changed_rows(base, database)
    OUT.mkdir(exist_ok=True)
    record = {
        "python": ".".join(map(str, sys.version_info[:2])),
        "owner_id": OWNER,
        "setup": setup_rows,
        "cases": outcomes,
        "run": run_rows,
    }
    (OUT / "vectors.json").write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
