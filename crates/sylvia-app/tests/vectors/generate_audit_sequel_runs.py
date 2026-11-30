"""Sequel situations of `tests/test_campaign_sequels.py` that `campaign_sequel_runs.json` does not reach,
through Python's owner (lane 1 test audit, `docs/rust-port/test-audit/lane-1.md`, gap M), beside
`generate_campaign_sequel_runs.py`, whose base, steps and `run` this reuses; its own scenarios
and files stay as they are.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B -X utf8 crates/sylvia-app/tests/vectors/generate_audit_sequel_runs.py

`audit_sequels/base/` holds the same base as `campaign_sequels/base/` (that generator's
`make_base`). Scenarios:
- `busy` (`test_active_gm_work_blocks_append_without_interrupting_it`): a preview, an append
  while the campaign session's agent work is held (refused, "work is running"), then the append;
- `reads` (`test_unresolved_preparation_remains_usable_in_the_next_adventure`): a preview and the
  append, then the session's narrative options and knowledge catalog, a player message, and a
  Campaign File update resolving the first adventure's open preparation and revealing its
  secret, and the context again;
- `knowledge-plan`, `knowledge-retained`, `knowledge-safe` (`tests/test_campaign_rules_update_knowledge.py`,
  gap L): the campaign's knowledge catalog, then `knowledge_variant`, a rules update of the
  campaign's own closure whose Setting adds one knowledge fact: the accepted Plan's own secret id
  (with no appended adventure, or after one), refused as a knowledge conflict with nothing
  changed; or a new fact after an appended adventure, adopted. The variant's archive is kept as
  `audit_sequels/<scenario>.archive` for the Rust test to install under the same identity.

A step with `holding_work` runs inside `agent_session_work` of that session. Each step records
its answer or failure; `<scenario>.final.sqlite3.gz` is the database after the last step.
Reference tooling only.
"""

from __future__ import annotations

import sys

if not sys.flags.utf8_mode:
    import subprocess

    flags = ["-X", "utf8", *(["-B"] if sys.flags.dont_write_bytecode else [])]
    sys.exit(subprocess.run([sys.executable, *flags, __file__, *sys.argv[1:]]).returncode)

import dataclasses  # noqa: E402
import enum  # noqa: E402
import gzip  # noqa: E402
import json  # noqa: E402
import shutil  # noqa: E402
import io  # noqa: E402
import tempfile  # noqa: E402
from collections.abc import Mapping, Sequence  # noqa: E402
from pathlib import Path  # noqa: E402

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import generate_campaign_sequel_runs as base  # noqa: E402  (seeds uuid4 and the import paths)

from sylvia_gm.application.authority import AuthorityOwner  # noqa: E402
from sylvia_gm.domain.session import SessionMessageKind  # noqa: E402
from tests.test_campaign_rules_update_knowledge import knowledge_variant  # noqa: E402

OUT = HERE / "audit_sequels"


def scenarios(facts: dict[str, str]) -> list[dict[str, object]]:
    campaign, session = facts["campaign"], facts["session"]
    preview = {"op": "preview", "campaign": campaign, "session": session, "source": "Second Signal"}
    return [
        {"name": "busy", "steps": [
            preview,
            {"op": "append", "holding_work": session},
            {"op": "append"},
            {"op": "context", "campaign": campaign, "session": session},
        ]},
        {"name": "reads", "steps": [
            preview,
            {"op": "append"},
            {"op": "narrative_options", "session": session},
            {"op": "knowledge_catalog", "session": session},
            {"op": "user_message", "session": session, "message": "keep-promise",
             "content": {"text": "I return the recorder."}},
            {"op": "campaign_file", "session": session, "update_id": "kept-promise",
             "basis": ["keep-promise"], "updates": [
                 {"operation": "update_plan_progress", "plan_item_id": "return-recorder",
                  "progress_status": "resolved", "progress_summary": "The keeper received it."},
                 {"operation": "reveal_secret", "secret_id": "keeper-promise", "audience": ["player"]}]},
            {"op": "context", "campaign": campaign, "session": session},
        ]},
        *[{"name": name, "steps": [
            *([preview, {"op": "append"}] if appended else []),
            {"op": "knowledge_catalog", "session": session},
            {"op": "knowledge_variant", "campaign": campaign, "session": session, "fact": fact},
            {"op": "complete_open_turn", "campaign": campaign},
            {"op": "rules_preview", "campaign": campaign},
            {"op": "rules_adopt", "activation_id": "adopt-reviewed"},
            {"op": "knowledge_catalog", "session": session},
            {"op": "context", "campaign": campaign, "session": session},
        ]} for name, appended, fact in (("knowledge-plan", False, "plan"), ("knowledge-retained", True, "plan"),
                                        ("knowledge-safe", True, "safe-additive-fact"))],
    ]


def answer(value: object) -> object:
    """`generate_rules_update_runs.plain`: dataclasses and enums as JSON values too."""
    if dataclasses.is_dataclass(value) and not isinstance(value, type):
        return {field.name: answer(getattr(value, field.name)) for field in dataclasses.fields(value)}
    if isinstance(value, enum.Enum):
        return value.value
    if isinstance(value, Mapping):
        return {str(key): answer(item) for key, item in value.items()}
    if isinstance(value, Sequence) and not isinstance(value, (str, bytes, bytearray)):
        return [answer(item) for item in value]
    return value


def run(owner: AuthorityOwner, database: Path, facts: dict[str, str], state: dict, step: dict) -> dict[str, object]:
    op = step["op"]
    try:
        if op == "narrative_options":
            return {"ok": base.plain(owner.campaign_narrative_options(step["session"]))}
        if op == "knowledge_catalog":
            return {"ok": base.plain(owner.campaign_knowledge_catalog(step["session"]))}
        if op == "user_message":
            message = owner.append_agent_message(session_id=step["session"], message_id=step["message"],
                                                 kind=SessionMessageKind.USER, content=step["content"])
            return {"ok": {"message_id": message.message_id, "sequence": message.sequence}}
        if op == "knowledge_variant":
            identity = step["fact"]
            if identity == "plan":
                catalog = owner.campaign_knowledge_catalog(step["session"])
                identity = next(item["id"] for item in catalog["secrets"] if item["source"] == "campaign_plan")
            step["fact_id"] = identity
            # Keep the exact bytes the variant installs, so the Rust test installs the same archive.
            install, installed = owner.install_package_archive, {}

            def capture(source, install_id):
                installed["data"] = source.read()
                return install(io.BytesIO(installed["data"]), install_id=install_id)

            owner.install_package_archive = capture
            try:
                candidate = knowledge_variant(owner, step["campaign"], identity)
            finally:
                del owner.install_package_archive
            state["archives"][state["scenario"]] = installed["data"]
            state["candidate"] = candidate.candidate_id
            return {"ok": [candidate.candidate_id, candidate.closure_sha256]}
        if op == "complete_open_turn":
            turn = owner.current_open_turn(step["campaign"])
            step["turn"] = turn
            if turn is not None:
                owner.complete_turn(step["campaign"], turn)
            return {"ok": turn}
        if op == "rules_preview":
            state["rules_preview"] = owner.preview_campaign_rules_update(step["campaign"], state["candidate"])
            step["candidate"] = state["candidate"]
            return {"ok": answer(state["rules_preview"])}
        if op == "rules_adopt":
            reviewed = state["rules_preview"]
            arguments = {key: reviewed[key] for key in
                         ("campaign_id", "candidate_id", "expected_revision", "expected_lock_id", "confirmation")}
            step.update(arguments)
            return {"ok": answer(owner.adopt_campaign_rules_update(**arguments, activation_id=step["activation_id"]))}
        if op == "campaign_file":
            result = owner.update_campaign_file(session_id=step["session"], update_id=step["update_id"],
                                                basis_message_ids=tuple(step["basis"]), updates=tuple(step["updates"]),
                                                turn_id=step.get("turn"))
            return {"ok": base.plain(result)}
    except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
        return {"error": type(error).__name__, "code": getattr(error, "code", None), "message": str(error)}
    if step.get("holding_work"):
        with owner.agent_session_work(step["holding_work"]):
            return base.run(owner, database, facts, state, step)
    return base.run(owner, database, facts, state, step)


def main() -> None:
    if OUT.exists():
        shutil.rmtree(OUT)
    (OUT / "base").mkdir(parents=True)
    records = []
    archives: dict[str, bytes] = {}
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        root = Path(scratch) / "base"
        root.mkdir()
        facts = base.make_base(root)
        for path in sorted(root.rglob("*")):
            relative = path.relative_to(root)
            if path.is_dir() or relative.parts[0] != "campaign-plans" and relative.name != base.DATABASE:
                continue
            target = OUT / "base" / (str(relative) + ".gz" if relative.name == base.DATABASE else relative)
            target.parent.mkdir(parents=True, exist_ok=True)
            data = path.read_bytes()
            target.write_bytes(gzip.compress(data, mtime=0) if relative.name == base.DATABASE else data)
        for scenario in scenarios(facts):
            folder = Path(scratch) / str(scenario["name"])
            shutil.copytree(root, folder, ignore=shutil.ignore_patterns("*-wal", "*-shm"))
            database = folder / base.DATABASE
            state: dict[str, object] = {"archives": archives, "scenario": scenario["name"]}
            runs = []
            with AuthorityOwner.open(database, base.OWNER, disconnect_grace_seconds=1.0) as owner:
                for step in scenario["steps"]:
                    runs.append({"step": step, "outcome": run(owner, database, facts, state, step)})
            base.checkpoint(database)
            (OUT / f"{scenario['name']}.final.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
            records.append({"name": scenario["name"], "runs": runs})
    for name, data in archives.items():
        # Not `.zip` or `.sylvia-gm-package`: `.gitignore` ignores both.
        (OUT / f"{name}.archive").write_bytes(data)
    record = {"python": sys.version.split()[0], "owner_id": base.OWNER, "facts": facts, "scenarios": records}
    (OUT / "audit_sequel_runs.json").write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode())


if __name__ == "__main__":
    main()
