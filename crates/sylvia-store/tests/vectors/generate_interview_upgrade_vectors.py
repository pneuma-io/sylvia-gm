"""A schema-9 profile with an Interview and an independent Builder chat, upgraded by Python's owner:
`tests/test_interview_schema_upgrade.py`'s fixture, made with its own helpers.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I -B crates/sylvia-store/tests/vectors/generate_interview_upgrade_vectors.py

Python's owner makes a guided draft, starts an independent Ruleset Builder chat from it, finishes
the Interview and binds the campaign basis. The changed tables are then rebuilt with their frozen
v9 definitions and the later additive schema removed, exactly as the test does, so the profile is
really schema 9 (`interview_upgrade/v9.sqlite3.gz`). Python's owner opens it, upgrading it at
startup with its pre-migration copy (`interview_upgrade/upgraded.sqlite3.gz`); the test checks the
snapshot and both session contexts are unchanged. `tests/interview_upgrade.rs` opens the same v9
bytes with the Rust owner and must reach Python's upgraded database, row for row. Reference tooling
only.
"""

from __future__ import annotations

import gzip
import random
import sqlite3
import sys
import tempfile
import uuid
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[3] / "src"))
sys.path.insert(0, str(HERE.parents[3]))

_IDENTITIES = random.Random(20261130)
uuid.uuid4 = lambda: uuid.UUID(int=_IDENTITIES.getrandbits(128), version=4)  # type: ignore[assignment]

from sylvia_gm.application.authority import AuthorityOwner  # noqa: E402
from sylvia_gm.domain.authority import PackageLock  # noqa: E402
from sylvia_gm.infrastructure import sqlite_campaign  # noqa: E402
from tests.test_interview_lifecycle import finish_interview, new_draft  # noqa: E402

OUT = HERE / "interview_upgrade"


def checkpoint(database: Path) -> bytes:
    connection = sqlite3.connect(database)
    connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    connection.close()
    return database.read_bytes()


def make_v9(database: Path) -> None:
    with AuthorityOwner.open(database, "seed") as owner:
        draft = new_draft(owner)
        chat = owner.start_interview_builder_chat(
            operation_id="build-rule", campaign_id=draft.campaign_id,
            parent_session_id=draft.builder_session_id, expected_construction_revision=0,
            purpose="ruleset", visible_answer="New Ruleset", child_session_id="rule-builder",
        )
        finish_interview(owner, draft)
        owner.bind_guided_campaign_basis(
            operation_id="bind", campaign_id=draft.campaign_id,
            display_name="The restored campaign", package_lock=PackageLock(entries=()),
            turn_id="construction", builder_session_id=draft.builder_session_id,
        )
        assert chat.child_session_id == "rule-builder"
    # The test's own reconstruction of the frozen v9 tables.
    with sqlite3.connect(database) as connection:
        connection.execute("PRAGMA foreign_keys = ON")
        connection.execute("BEGIN IMMEDIATE")
        connection.execute("PRAGMA defer_foreign_keys = ON")
        for table in ("campaign_operations", "campaign_constructions"):
            connection.execute(f"CREATE TEMP TABLE old_{table} AS SELECT * FROM {table}")
        connection.execute("DROP TABLE campaign_constructions")
        connection.execute("DROP TABLE campaign_operations")
        operations_sql = sqlite_campaign.CAMPAIGN_IDENTITY_DELTA_SQL.split(
            "CREATE TABLE campaign_operations (", 1,
        )[1].split("CREATE TABLE campaign_constructions (", 1)[0].rstrip().rstrip(";")
        connection.execute("CREATE TABLE campaign_operations (" + operations_sql)
        construction_sql = sqlite_campaign.CAMPAIGN_IDENTITY_DELTA_SQL.split(
            "CREATE TABLE campaign_constructions (", 1,
        )[1]
        connection.execute("CREATE TABLE campaign_constructions (" + construction_sql)
        for table in ("campaign_operations", "campaign_constructions"):
            connection.execute(f"INSERT INTO {table} SELECT * FROM old_{table}")
            connection.execute(f"DROP TABLE old_{table}")
        connection.execute("DROP TABLE provider_private_records")
        for table in ("agent_sessions", "standalone_builder_chats"):
            for column in ("reasoning_effort", "reasoning_effort_once"):
                connection.execute(f"ALTER TABLE {table} DROP COLUMN {column}")
        connection.execute("DELETE FROM schema_migrations WHERE version > 9")
        connection.execute("PRAGMA user_version = 9")
    connection.close()


def main() -> None:
    OUT.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        database = Path(scratch) / "authority.sqlite3"
        make_v9(database)
        connection = sqlite3.connect(database)
        connection.execute("VACUUM")
        connection.close()
        (OUT / "v9.sqlite3.gz").write_bytes(gzip.compress(checkpoint(database), mtime=0))
        with AuthorityOwner.open(database, "upgrade"):
            pass
        assert (Path(scratch) / "migration-sources" / "authority.pre-migration-v9.sqlite3").is_file()
        (OUT / "upgraded.sqlite3.gz").write_bytes(gzip.compress(checkpoint(database), mtime=0))


if __name__ == "__main__":
    main()
