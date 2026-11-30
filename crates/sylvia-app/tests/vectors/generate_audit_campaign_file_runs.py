"""Campaign File save failures through Python's owner (lane 1 test audit,
`docs/rust-port/test-audit/lane-1.md`, gap I: `tests/test_campaign_character_updates.py` and
`tests/test_campaign_inventory.py`), beside `generate_campaign_file_runs.py`, whose bases, steps and
recorder this reuses; its own runs and files stay as they are.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_audit_campaign_file_runs.py

The Python tests make a save fail by replacing a store method; here a real SQLite trigger refuses
the write, so both owners meet the same failure:
- `audit_campaign_file/campaign_file_runs.json` on that generator's rule-less base: the
  entities, fallback holdings, then a transfer with a note whose note insert a trigger refuses (the whole batch is
  refused as `campaign_file_save_failed` and nothing changes), the trigger dropped, and the same
  update admitted;
- `audit_campaign_file/campaign_file_srd_runs.json` on the SRD Lite base built at test time: a
  character update with a note whose bookkeeping action insert a trigger refuses
  (`campaign_file_save_failed`), the trigger dropped, and the same update admitted.

Reference tooling only.
"""

from __future__ import annotations

import gzip
import io
import shutil
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import generate_campaign_file_runs as base  # noqa: E402  (import paths and fixtures)
import installed_base  # noqa: E402

from sylvia_gm.application.authority import AuthorityOwner  # noqa: E402
from sylvia_gm.application.bundled_packages import bundled_srd_archive  # noqa: E402

OUT = HERE / "audit_campaign_file"
REFUSE_NOTE = ("CREATE TRIGGER refuse_note BEFORE INSERT ON campaign_continuity_records "
               "WHEN NEW.record_id = 'loan-note' BEGIN SELECT RAISE(ABORT, 'controlled save failure'); END")
REFUSE_ACTION = ("CREATE TRIGGER refuse_action BEFORE INSERT ON actions "
                 "BEGIN SELECT RAISE(ABORT, 'controlled save failure'); END")


def run_plain(database: Path) -> list[dict[str, object]]:
    with AuthorityOwner.open(database, base.OWNER) as owner:
        runs = base.Runs(owner, database)
        s, b = "session-planless", ["m2"]
        runs.update("the entities the holdings name", s, "notes-1", [
            base.entity("mira"), base.entity("waystation", "place"), base.entity("chest", "object")], ["m1"])
        runs.update("the fallback inventory", s, "inventory-1", [
            {"operation": "update_inventory", "expected_revision": owner.snapshot("planless").revision,
             "holdings": [base.holding()]}], b)
        seeded = owner.snapshot("planless").revision
        transfer = [{"operation": "update_inventory", "expected_revision": seeded, "transfers": [
            {"source_id": "arrows-store", "destination_id": "arrows-mira", "quantity": 2, "holder_id": "mira"}]},
            base.memory("loan-note", "Mira borrowed two arrows.")]
        runs.sql("a trigger refusing the note", REFUSE_NOTE, [])
        runs.update("a transfer whose note cannot be saved", s, "inventory-2", transfer, b)
        runs.sql("the trigger dropped", "DROP TRIGGER refuse_note", [])
        runs.update("the same transfer saved", s, "inventory-2", transfer, b)
        return runs.runs


def run_srd(database: Path) -> list[dict[str, object]]:
    with AuthorityOwner.open(database, base.OWNER) as owner:
        runs = base.Runs(owner, database)
        s, b = "session-bookkeeping", ["borrow"]
        update = [{"operation": "update_character", "participant_id": "hero",
                   "expected_revision": owner.snapshot("bookkeeping").revision,
                   "fields": {"inventory": ["chain_mail", "greatsword", "two_person_tent"]}},
                  base.memory("tent-loan", "The tent must be returned tomorrow.")]
        runs.sql("a trigger refusing the bookkeeping action", REFUSE_ACTION, [])
        runs.update("a character update that cannot be saved", s, "loan-1", update, b)
        runs.sql("the trigger dropped", "DROP TRIGGER refuse_action", [])
        runs.update("the same update saved", s, "loan-1", update, b)
        return runs.runs


def main() -> None:
    OUT.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        database = Path(scratch) / "plain.sqlite3"
        base.seed_plain(database)
        (OUT / "base.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
        runs = run_plain(database)
        installed_base.checkpoint(database)
        (OUT / "final.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
        base.write(OUT / "campaign_file_runs.json", {"python": sys.version.split()[0], "owner_id": base.OWNER,
                                                     "runs": runs})

        srd = Path(scratch) / "srd.sqlite3"
        installed_base.seed_copy(srd)
        with AuthorityOwner.open(srd, base.OWNER) as owner:
            owner.install_package_archive(io.BytesIO(bundled_srd_archive()), install_id="srd")
        installed_base.checkpoint(srd)
        digests = installed_base.table_digests(srd)
        installed = Path(scratch) / "srd-installed.sqlite3"
        shutil.copyfile(srd, installed)
        base.seed_srd(srd)
        setup = installed_base.changed_rows(installed, srd)
        start = Path(scratch) / "srd-base.sqlite3"
        shutil.copyfile(srd, start)
        srd_runs = run_srd(srd)
        installed_base.checkpoint(srd)
        changed = installed_base.changed_rows(start, srd)
        base.write(OUT / "campaign_file_srd_runs.json", {
            "python": sys.version.split()[0], "owner_id": base.OWNER, "install_id": "srd",
            "installed_table_digests": digests, "setup_tables": setup, "runs": srd_runs,
            "final_changed_tables": changed})


if __name__ == "__main__":
    main()
