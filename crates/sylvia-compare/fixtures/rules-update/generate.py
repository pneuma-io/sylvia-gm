"""The profile for the campaign-rules-update browser session, built by Python's own install path
(lane 1 test audit, G-CJS-2).

Run with the snapshot's interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-compare/fixtures/rules-update/generate.py

`rules-update.sqlite3` is what `tests/rules_update_ui_owner.py` sets up before it serves
`tests/frontend_campaign_rules_update.browser.cjs`: the synthetic clockwork package 1 with a status
panel installed as `old`; package 2, which adds a Journal window panel, as `new`; package 3 without
the panel, which conflicts, as `conflict`; and two campaigns on `old`, `running` (counter 9) and
`other` (counter 42), each with its first turn completed. Checkpointed into a single file.
Reference tooling only; retired with the Python source.
"""

from __future__ import annotations

import sqlite3
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path[:0] = [str(ROOT / "src"), str(ROOT)]

from sylvia_gm.application.authority import AuthorityOwner  # noqa: E402
from sylvia_gm.domain.package_library import content_root_for_record  # noqa: E402
from tests.test_alpha_f3_package_publication import _clockwork, _install, _surface  # noqa: E402
from tests.test_campaign_rules_update import campaign, package  # noqa: E402


def main() -> None:
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        database = Path(scratch) / "authority.sqlite3"
        with AuthorityOwner.open(database, "synthetic-ui") as owner:
            old_record, old_files = _clockwork("1")
            old_record["ui_surfaces"].append(_surface("status", "clockwork.counter"))
            old_record["content_sha256"] = content_root_for_record(old_record)
            old = _install(owner, ((old_record, old_files),), "old")
            new_record, new_files = package("2")
            new_record["ui_surfaces"].append(_surface("status", "clockwork.counter"))
            new_record["ui_surfaces"][1]["title"] = "Journal"
            new_record["ui_surfaces"][1]["default_placement"] = "window"
            new_record["content_sha256"] = content_root_for_record(new_record)
            _install(owner, ((new_record, new_files),), "new")
            _install(owner, (package("3", panel=False),), "conflict")
            campaign(owner, old)
            campaign(owner, old, "other", state=42)
        connection = sqlite3.connect(database)
        connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
        connection.execute("PRAGMA journal_mode=DELETE")
        connection.close()
        (HERE / "rules-update.sqlite3").write_bytes(database.read_bytes())
    print("wrote", HERE / "rules-update.sqlite3")


if __name__ == "__main__":
    main()
