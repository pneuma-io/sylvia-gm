"""Rules updates that must survive play, backup, export and recovery (lane 1 test audit, gap L's open
part; `docs/rust-port/test-audit/lane-1.md`), beside `generate_rules_update_runs.py`, whose step
format and `run` this reuses; its own scenarios and files stay as they are.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_audit_rules_update_portable_runs.py

Two scenarios from `tests/test_campaign_rules_update_bindings.py`, each on its own base
(`audit_rules_update/<scenario>/base.sqlite3.gz`):

- `level-up` (`test_actual_lite_level_up_after_update_retains_earned_progress_on_recovery`): an SRD
  Lite advancement campaign (`test_srd_advancement`'s `create`) with a retained 2.0.0 variant
  installed; the update reviewed and adopted, an award and a level-up after it (the level-up waits
  for its choice, which is answered), then the original rules reviewed and adopted back;
- `portable` (`test_owner_stamped_compatible_authority_survives_backup_export_and_recovery`): the
  accepted-Plan campaign of the test's `plan_setup`; the compatible update adopted and the Plan's
  consumers read (both references, both searches, the knowledge catalog), then an export and a
  backup; the backup opens and a fresh database recovers the export, each read the same way, and
  the adoption replays.

Each step records its answer or failure. `final.sqlite3.gz` is each scenario's last database (for
`portable`, the recovered one; `backup.sqlite3.gz` is the backup). `tests/audit_rules_update.rs`
runs the same steps, with Rust's own export, backup and recovery. Reference tooling only.
"""

from __future__ import annotations

import gzip
import json
import sys
import tempfile
from dataclasses import replace
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import generate_rules_update_runs as base  # noqa: E402  (seeds uuid4 and the import paths)
from sylvia_gm.application.authority import AuthorityOwner  # noqa: E402

OUT = HERE / "audit_rules_update"


def plain_command(command) -> dict:  # noqa: ANN001
    value = base.plain(command)
    value.pop("__class__", None)
    return value


def recorder(runs: list):
    def record(step: dict, call) -> object:  # noqa: ANN001
        value = None
        try:
            value = call()
            outcome: dict = {"ok": base.plain(value)}
        except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
            outcome = {"error": type(error).__name__, "code": getattr(error, "code", None), "message": str(error)}
        runs.append({"step": step, "outcome": outcome})
        return value
    return record


def level_up(scratch: Path) -> dict:
    from tests.test_campaign_rules_update_bindings import install_variant, retained_package_drafts
    from tests.test_srd_advancement import build, command, create

    folder = OUT / "level-up"
    folder.mkdir(parents=True, exist_ok=True)
    database = scratch / "level-up.sqlite3"
    with AuthorityOwner.open(database, "test") as owner:
        create(owner)
        before = owner.snapshot("advancement")
        old = next(c for c in owner.package_candidates() if c.package_lock == before.package_lock)
        drafts = retained_package_drafts(owner, old.candidate_id, include_setting=True)
        new = install_variant(owner, drafts, "2.0.0")
        owner.complete_turn("advancement", "turn")
    base.checkpoint(database)
    (folder / "base.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
    runs: list = []
    record = recorder(runs)
    candidates = {"old": old.candidate_id, "new": new.candidate_id}
    previews: dict = {}
    with AuthorityOwner.open(database, "test") as owner:
        def step(entry: dict) -> dict:
            outcome = base.run(owner, entry, candidates, previews)
            runs.append({"step": entry, "outcome": outcome})
            return outcome
        step(base.preview("advancement", "new", "update"))
        step(base.adopt("update", "adopt-update"))
        step({"op": "open_turn", "campaign": "advancement", "turn": "after-update"})
        award = replace(command(owner, "award_srd_advancement", {
            "award_id": "rescue", "xp": 0, "evidence": "The synthetic rescue was resolved."}, "earned-after-update"),
            turn_id="after-update")
        record({"op": "act", "command": plain_command(award)}, lambda: owner.execute_action(award))
        level = replace(command(owner, "level_up_srd_character", build(owner), "level-after-update"),
                        turn_id="after-update")
        waiting = record({"op": "act", "command": plain_command(level)}, lambda: owner.execute_action(level))
        answer = {"campaign_id": "advancement", "action_id": waiting.action_id, "resolution_id": "confirm",
                  "owner_id": "test", "expected_revision": waiting.basis_revision,
                  "choice_id": waiting.choice.choice_id, "option_id": "apply", "session_id": None,
                  "choice_sequence": 0}
        from sylvia_gm.application.authority import ResolveMechanicsChoiceCommand
        resolution = ResolveMechanicsChoiceCommand(**{k: v for k, v in answer.items() if k != "session_id"})
        applied = record({"op": "resolve", "command": answer}, lambda: owner.resolve_mechanics_choice(resolution))
        assert applied.status.value == "committed", applied
        progress = owner.snapshot("advancement")
        assert progress.participants[0].data["level"] == 2
        step({"op": "complete_turn", "campaign": "advancement", "turn": "after-update"})
        step(base.preview("advancement", "old", "recovery"))
        step(base.adopt("recovery", "recover-lite"))
        assert owner.snapshot("advancement").participants == progress.participants
    base.checkpoint(database)
    (folder / "final.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
    return {"name": "level-up", "owner_id": "test", "runs": runs}


def portable(scratch: Path) -> dict:
    import tests.test_campaign_rules_update_bindings as bindings

    folder = OUT / "portable"
    folder.mkdir(parents=True, exist_ok=True)
    setup = bindings.plan_setup._get_wrapped_function()(scratch)  # the test's fixture, a generator
    fixture = next(setup)
    fixture.owner.close()
    database = fixture.database
    base.checkpoint(database)
    (folder / "base.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
    runs: list = []
    record = recorder(runs)
    campaign, session = fixture.campaign_id, fixture.session_id
    candidates = {"new": fixture.new.candidate_id}
    previews: dict = {}

    def consumers(owner: AuthorityOwner) -> None:
        for source, path in (("ruleset", "rules/guide.md"), ("campaign_setting", "locations/relay.md")):
            record({"op": "reference", "campaign": campaign, "source": source, "path": path},
                   lambda: owner.read_campaign_reference(campaign, source=source, path=path))
            query = "retained reference" if source == "ruleset" else "relay"
            record({"op": "search", "campaign": campaign, "query": query, "sources": [source]},
                   lambda: owner.search_campaign_knowledge(campaign, query=query, sources=(source,)))
        record({"op": "catalog", "session": session}, lambda: owner.campaign_knowledge_catalog(session))

    archive, backup = scratch / "compatible-update.sylvia-gm-campaign", scratch / "compatible-update-backup.sqlite3"
    with AuthorityOwner.open(database, "plan-update") as owner:
        def step(entry: dict) -> dict:
            outcome = base.run(owner, entry, candidates, previews)
            runs.append({"step": entry, "outcome": outcome})
            return outcome
        step(base.preview(campaign, "new", "update"))
        adopted = step(base.adopt("update", "adopt-update"))
        consumers(owner)
        owner.export_campaign("export-compatible", campaign, archive)
        runs.append({"step": {"op": "export", "operation": "export-compatible", "campaign": campaign},
                     "outcome": {"ok": None}})
        owner.backup_database(backup)
        runs.append({"step": {"op": "backup"}, "outcome": {"ok": None}})
    with AuthorityOwner.open(backup, "compatible-backup") as owner:
        runs.append({"step": {"op": "open_backup"}, "outcome": {"ok": None}})
        consumers(owner)
    recovered = scratch / "recovered.sqlite3"
    with AuthorityOwner.open(recovered, "compatible-recovery") as owner:
        owner.recover_campaign(recovery_id="recover-compatible", source=archive)
        runs.append({"step": {"op": "recover", "recovery": "recover-compatible"}, "outcome": {"ok": None}})
        consumers(owner)
        replay = base.adopt("update", "adopt-update")
        again = base.run(owner, replay, candidates, {"update": previews["update"]})
        runs.append({"step": replay, "outcome": again})
        assert again["ok"]["replayed"] is True and adopted["ok"]["replayed"] is False, (again, adopted)
    base.checkpoint(backup)
    base.checkpoint(recovered)
    (folder / "backup.sqlite3.gz").write_bytes(gzip.compress(backup.read_bytes(), mtime=0))
    (folder / "final.sqlite3.gz").write_bytes(gzip.compress(recovered.read_bytes(), mtime=0))
    try:
        next(setup)
    except StopIteration:
        pass
    return {"name": "portable", "owner_id": "plan-update", "runs": runs}


def main() -> None:
    OUT.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        scenarios = []
        for name, make in (("level-up", level_up), ("portable", portable)):
            folder = Path(scratch) / name
            folder.mkdir()
            scenarios.append(make(folder))
    record = {"python": sys.version.split()[0], "scenarios": scenarios}
    (OUT / "audit_rules_update_portable_runs.json").write_bytes(
        (json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))
    for scenario in scenarios:
        print(scenario["name"], [(run["step"]["op"], "ok" if "ok" in run["outcome"] else run["outcome"]["message"][:50])
                                 for run in scenario["runs"]])


if __name__ == "__main__":
    main()
