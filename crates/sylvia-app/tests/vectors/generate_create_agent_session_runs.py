"""A campaign's own agent session through Python's owner: `AuthorityOwner.create_agent_session`.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_create_agent_session_runs.py

One base (`create_agent_session/base.sqlite3.gz`): `tests/test_alpha_f3_package_publication.py`'s
clockwork Ruleset installed and one DM campaign created. The steps: a DM session with a given
identity, one without (named `session-<uuid4 hex>`, `uuid.uuid4` seeded here) and one with an
empty identity (named the same way), a Builder-role session and one with a selected skill;
refused: a missing campaign (`_campaign_work`), a session identity taken, a parent session with
no scope (the record's own check) and a padded provider identity.

Each step records its answer or failure; `final.sqlite3.gz` is the database after the steps.
Reference tooling only.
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
from collections.abc import Mapping, Sequence
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[3]
sys.path.insert(0, str(REPOSITORY / "src"))
sys.path.insert(0, str(REPOSITORY))

# `SessionApplication.create_agent_session` names a session with `uuid.uuid4().hex`; seeded, so
# every run records the same identities.
_IDENTITIES = random.Random(20261129)
uuid.uuid4 = lambda: uuid.UUID(int=_IDENTITIES.getrandbits(128), version=4)  # type: ignore[assignment]

from sylvia_gm.application.authority import AuthorityOwner, CampaignCreate  # noqa: E402
from sylvia_gm.domain.authority import WriterRole  # noqa: E402
from tests.test_alpha_f3_package_publication import _clockwork, _install  # noqa: E402

OUT = HERE / "create_agent_session"
OWNER = "session-owner"
CAMPAIGN = "campaign-one"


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


def setup(owner: AuthorityOwner) -> None:
    candidate = _install(owner, (_clockwork("1"),), "clockwork").candidate_id
    lock = owner._store.package_candidate(candidate).package_lock
    owner.create_campaign(CampaignCreate(
        display_name="Synthetic campaign", writer=WriterRole.DM, package_lock=lock,
        turn_id="turn-one", campaign_id=CAMPAIGN,
    ))


def session(name: str, session_id: str | None, **overrides: object) -> dict[str, object]:
    return {"name": name, "campaign_id": CAMPAIGN, "role": "dm", "provider_id": "ruleset-test",
            "model_id": "ruleset-test/scripted", "session_id": session_id, "parent_session_id": None,
            "selected_skill": None, **overrides}


STEPS = [
    session("a given identity", "dm-session"),
    session("no identity", None),
    session("an empty identity", ""),
    session("a Builder role", "builder-session", role="builder"),
    session("a selected skill", "skill-session", selected_skill="build_ruleset"),
    session("a missing campaign", "absent-session", campaign_id="absent"),
    session("an identity taken", "dm-session"),
    session("a parent with no scope", "child-session", parent_session_id="dm-session",
            selected_skill="build_ruleset"),
    session("a padded provider", "padded-session", provider_id=" ruleset-test "),
]


def run(owner: AuthorityOwner, step: dict[str, object]) -> dict[str, object]:
    try:
        result = owner.create_agent_session(
            campaign_id=str(step["campaign_id"]), role=WriterRole(step["role"]),
            provider_id=str(step["provider_id"]), model_id=str(step["model_id"]),
            session_id=step["session_id"], parent_session_id=step["parent_session_id"],  # type: ignore[arg-type]
            selected_skill=step["selected_skill"],  # type: ignore[arg-type]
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
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        database = Path(scratch) / "authority.sqlite3"
        with AuthorityOwner.open(database, OWNER) as owner:
            setup(owner)
        checkpoint(database)
        (OUT / "base.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
        with AuthorityOwner.open(database, OWNER) as owner:
            runs = [{"step": step, "outcome": run(owner, step)} for step in STEPS]
        checkpoint(database)
        (OUT / "final.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
    record = {"python": ".".join(map(str, sys.version_info[:2])), "owner_id": OWNER, "runs": runs}
    (OUT / "create_agent_session_runs.json").write_bytes(
        (json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8")
    )


if __name__ == "__main__":
    main()
