"""A campaign with two adventures exported, backed up and recovered (lane 1 test audit, gap M's
open part; `docs/rust-port/test-audit/lane-1.md`), beside `generate_audit_sequel_runs.py`, whose
base and steps this reuses; its own scenarios and files stay as they are.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B -X utf8 crates/sylvia-app/tests/vectors/generate_audit_sequel_portable_runs.py

`tests/test_campaign_sequels.py::test_export_recovery_and_backup_retain_both_adventures_without_library`:
on the sequel base, the second adventure reviewed and appended, the first finished as the test's
`_finish` earns an ending (a turn, the player's message, every required story item and the
ending resolved in the Campaign File, a narration attempt and its canonical references), then the
campaign exported and the database backed up. A fresh database recovers the export: its snapshot,
adventures and endings equal those before the export, and the lost acknowledgement's append
replays to the same receipt; the backup opens with the same snapshot and adventures. The
equalities are recorded as steps (`same_*`), which the Rust test checks the same way on its own
owner. `audit_sequels/portable.recovered.sqlite3.gz` and `portable.backup.sqlite3.gz` are the
recovered and backed-up databases. Reference tooling only.
"""

from __future__ import annotations

import gzip
import json
import shutil
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import generate_audit_sequel_runs as audit  # noqa: E402  (its base, run and import paths)
from sylvia_gm.application.authority import AuthorityOwner  # noqa: E402
from sylvia_gm.domain.authority import ProseChannel  # noqa: E402
from sylvia_gm.domain.campaign_ending import required_story_items  # noqa: E402

base = audit.base
OUT = audit.OUT
FINISH_TEXT = "The report is delivered. The crew retains its promise to the operator."


def main() -> None:
    steps: list[dict] = []
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        root = Path(scratch) / "base"
        root.mkdir()
        facts = base.make_base(root)
        campaign, session = facts["campaign"], facts["session"]
        folder = Path(scratch) / "portable"
        shutil.copytree(root, folder, ignore=shutil.ignore_patterns("*-wal", "*-shm"))
        database = folder / base.DATABASE
        state: dict[str, object] = {"archives": {}, "scenario": "portable"}
        owner_context = AuthorityOwner.open(database, base.OWNER, disconnect_grace_seconds=1.0)
        owner = owner_context.__enter__()
        remembered: dict[str, object] = {}

        def step(entry: dict, outcome: dict) -> None:
            steps.append({"step": entry, "outcome": outcome})

        def run(entry: dict) -> dict:
            outcome = audit.run(owner, database, facts, state, entry)
            step(entry, outcome)
            return outcome

        def reads() -> dict[str, object]:
            return {"snapshot": owner.snapshot(campaign), "adventures": owner._store.campaign_adventures(campaign),
                    "endings": owner.session_history_page(session).campaign_endings}

        run({"op": "preview", "campaign": campaign, "session": session, "source": "Second Signal"})
        appended = run({"op": "append"})
        assert "ok" in appended, appended
        # `_finish(owner, campaign, session, plan, "next")`, one recorded step each.
        plan = owner.accepted_campaign_plan(campaign).content["campaign_plan"]
        turn = owner.current_open_turn(campaign)
        if turn is None:
            turn = "next-turn"
            owner.open_turn(campaign, turn)
            step({"op": "open_turn", "campaign": campaign, "turn": turn}, {"ok": None})
        run({"op": "user_message", "session": session, "message": "next-input", "content": {"text": "Return the report."}})
        ending = "ending:" + plan["ending"]["outcomes"][0]["id"]
        run({"op": "campaign_file", "session": session, "update_id": "next-progress", "basis": ["next-input"],
             "turn": turn, "updates": [{"operation": "update_plan_progress", "plan_item_id": identity,
                                        "progress_status": "resolved", "progress_summary": "The report was delivered."}
                                       for identity in [*sorted(required_story_items(plan)), ending]]})
        owner.start_narration_attempt(campaign_id=campaign, attempt_id="next-reply", turn_id=turn, cancel=lambda: None)
        owner.emit_narration_token(campaign, "next-reply", ProseChannel.TALK, FINISH_TEXT)
        events = owner.complete_narration_attempt(campaign, "next-reply")
        owner.append_session_canonical_references(session, events)
        step({"op": "narrate", "campaign": campaign, "session": session, "attempt": "next-reply", "turn": turn,
              "text": FINISH_TEXT}, {"ok": len(events)})
        remembered.update(reads())
        archive = Path(scratch) / "expanded.sylvia-gm-campaign"
        backup = Path(scratch) / "backup.sqlite3"
        owner.export_campaign("export-expanded", campaign, archive)
        step({"op": "export", "operation": "export-expanded", "campaign": campaign}, {"ok": None})
        owner.backup_database(backup)
        step({"op": "backup"}, {"ok": None})
        owner_context.__exit__(None, None, None)

        recovered_db = Path(scratch) / "clean" / "recovered.sqlite3"
        recovered_db.parent.mkdir()
        owner_context = AuthorityOwner.open(recovered_db, "sequel-recovery")
        owner = owner_context.__enter__()
        owner.recover_campaign(recovery_id="recover-expanded", source=archive)
        step({"op": "recover", "recovery": "recover-expanded"}, {"ok": None})
        now = reads()
        for key in ("snapshot", "adventures", "endings"):
            same = now[key] == remembered[key]
            assert same, key
            step({"op": f"same_{key}"}, {"ok": same})
        replay = run({"op": "append"})
        assert replay == appended, (replay, appended)
        owner_context.__exit__(None, None, None)

        owner_context = AuthorityOwner.open(backup, "sequel-backup")
        owner = owner_context.__enter__()
        step({"op": "open_backup"}, {"ok": None})
        now = reads()
        for key in ("snapshot", "adventures"):
            same = now[key] == remembered[key]
            assert same, key
            step({"op": f"same_{key}"}, {"ok": same})
        owner_context.__exit__(None, None, None)
        base.checkpoint(recovered_db)
        base.checkpoint(backup)
        (OUT / "portable.recovered.sqlite3.gz").write_bytes(gzip.compress(recovered_db.read_bytes(), mtime=0))
        (OUT / "portable.backup.sqlite3.gz").write_bytes(gzip.compress(backup.read_bytes(), mtime=0))
    record = {"python": sys.version.split()[0], "owner_id": base.OWNER, "facts": facts, "steps": steps}
    (OUT / "portable_runs.json").write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode())
    for item in steps:
        print(item["step"]["op"], json.dumps(item["outcome"])[:100])


if __name__ == "__main__":
    main()
