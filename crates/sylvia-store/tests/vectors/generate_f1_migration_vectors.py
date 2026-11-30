"""An exact F1 database with a played campaign, migrated by Python's owner at startup:
`tests/test_alpha_f2_event_protocol.py`'s `_f1_seed`, as both
`test_f2_migrates_an_exact_f1_database_without_changing_its_f1_snapshot` and
`test_alpha_f3_package_publication.py`'s `test_f3_migrates_exact_f2_schema_without_inventing_missing_package_bytes`
use it.

Run with the snapshot's interpreter, from the repository root:

    .venv/Scripts/python.exe -I -B crates/sylvia-store/tests/vectors/generate_f1_migration_vectors.py

It writes `f1_migration/f1.sqlite3.gz` (the seed, schema 1) and `f1_migration/migrated.sqlite3.gz`
(Python's owner opened it: migrations 2 and 3, the F1 rows unchanged, no package bytes invented).
`tests/f1_migration.rs` opens the same seed with the Rust owner and must reach Python's migrated
database, schema and every row. Reference tooling only.
"""

from __future__ import annotations

import gzip
import importlib.util
import sqlite3
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path.insert(0, str(ROOT / "src"))
sys.path.insert(0, str(ROOT))

from sylvia_gm.application.authority import AuthorityOwner  # noqa: E402

OUT = HERE / "f1_migration"


def checkpoint(database: Path) -> bytes:
    connection = sqlite3.connect(database)
    connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    connection.close()
    return database.read_bytes()


def main() -> None:
    spec = importlib.util.spec_from_file_location("f2_fixture_module", ROOT / "tests" / "test_alpha_f2_event_protocol.py")
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    OUT.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        database = Path(scratch) / "authority.sqlite3"
        module._f1_seed(database)
        (OUT / "f1.sqlite3.gz").write_bytes(gzip.compress(checkpoint(database), mtime=0))
        with AuthorityOwner.open(database, "owner-f3"):
            pass
        (OUT / "migrated.sqlite3.gz").write_bytes(gzip.compress(checkpoint(database), mtime=0))


if __name__ == "__main__":
    main()
