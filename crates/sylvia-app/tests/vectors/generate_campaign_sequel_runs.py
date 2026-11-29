"""Appending an authored adventure through Python's owner: `campaign_sequels`.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_campaign_sequel_runs.py

The base is `tests/test_campaign_sequels.py`'s `sequel` fixture, run as it is: a campaign whose
first adventure is played to an open-world ending through real continuity and narration commits,
and a saved reusable adventure ("Second Signal") in the owner's library. The generator adds two
more saved adventures to the same library, each made from "Second Signal" with the fixture's own
validator and package snapshot, to reach the preview's refusals: one repeating a retained private
fact as a new secret, and one whose package snapshot file is then removed. (The fixture's Setting
declares no characters, so the fixed-character and companion refusals are not reachable here.)

`base/` holds the base: `campaigns.sqlite3.gz` and the library (`campaign-plans/`). Each scenario
starts from a copy of it and runs its steps through the owner (`preview_campaign_sequel`,
`append_campaign_sequel`, `campaign_sequel_context`, plus the setup steps a scenario needs). An
`append` step's request is built from the scenario's latest successful preview, with the step's
overrides. Each step records its answer or failure; `<scenario>.final.sqlite3.gz` is the database
after the last step. `uuid.uuid4` is a counter so the record is reproducible, and the generator
always runs in UTF-8 mode (it starts itself again with `-X utf8`). Reference tooling only.
"""

from __future__ import annotations

import copy
import gzip
import json
import shutil
import sqlite3
import sys
import tempfile
import uuid
from collections.abc import Mapping, Sequence
from pathlib import Path
from types import SimpleNamespace

# `tests/test_builder_library.install_character_packages` reads its fixtures in the locale's
# encoding, so the base's package snapshot depends on UTF-8 mode: always run in it, as Linux does.
if not sys.flags.utf8_mode:
    import subprocess

    flags = ["-X", "utf8", *(["-I"] if sys.flags.isolated else []), *(["-B"] if sys.flags.dont_write_bytecode else [])]
    sys.exit(subprocess.run([sys.executable, *flags, __file__, *sys.argv[1:]]).returncode)

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[3]
sys.path.insert(0, str(REPOSITORY / "src"))
sys.path.insert(0, str(REPOSITORY))

_counter = iter(range(1, 1 << 30))
uuid.uuid4 = lambda: uuid.UUID(int=next(_counter), version=4)  # noqa: E731

from sylvia_gm.application.authority import AuthorityOwner  # noqa: E402
from sylvia_gm.application.reusable_plans import (  # noqa: E402
    reusable_campaign_plan_catalog,
    save_reusable_campaign_plan,
)
from sylvia_gm.domain.authority import ProseChannel  # noqa: E402
from sylvia_gm.domain.session import SessionMessageKind  # noqa: E402

import tests.test_campaign_sequels as fixture  # noqa: E402

OUT = HERE / "campaign_sequels"
OWNER = "sequel-test"
DATABASE = "campaigns.sqlite3"
REVIEW = fixture.REVIEW


def checkpoint(database: Path) -> None:
    connection = sqlite3.connect(database)
    connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    connection.close()


def make_base(folder: Path) -> dict[str, str]:
    """The fixture's campaign and library, then the extra saved adventures."""
    saved: dict[str, object] = {}
    original_save = fixture.save_reusable_campaign_plan

    def recording_save(storage_root, **arguments):
        saved.update(arguments)
        return original_save(storage_root, **arguments)

    fixture.save_reusable_campaign_plan = recording_save
    try:
        body = fixture.sequel._get_wrapped_function()
        steps = body(folder, None, SimpleNamespace(param=None))
        _owner, campaign, session, _database, _source = next(steps)
        source = copy.deepcopy(saved["source_payload"])

        def save(operation: str, title: str, change) -> None:
            payload = copy.deepcopy(source)
            payload.update(id=operation, title=title)
            change(payload)
            save_reusable_campaign_plan(
                folder,
                operation_id=operation,
                source_payload=payload,
                source_markdown=f"# {title}\nAnother investigation.",
                validate_plan=saved["validate_plan"],
                package_snapshot=saved["package_snapshot"],
            )

        save("repeated-fact", "Repeated Fact", lambda payload: payload.update(secrets=[{
            "id": "new-unknown-promise",
            "fact": "The keeper is still owed a recorder.",
            "known_by": [],
            "reveal": {"condition": "Rediscover the promise.", "from_act": "act-1"},
        }]))
        save("missing-closure", "Missing Closure", lambda payload: None)
        steps.close()
    finally:
        fixture.save_reusable_campaign_plan = original_save
    titles = {row.title: row.artifact_id for row in reusable_campaign_plan_catalog(folder)}
    missing = next(folder.joinpath("campaign-plans").rglob(f"*{titles['Missing Closure']}*"), None)
    if missing is None:
        raise SystemExit("cannot find the Missing Closure artifact")
    removed = list(missing.rglob("*.sylvia-gm-package")) if missing.is_dir() else []
    if not removed:
        raise SystemExit("the Missing Closure artifact has no package snapshot file")
    for path in removed:
        path.unlink()
    checkpoint(folder / DATABASE)
    return {"campaign": campaign, "session": session, **{f"source:{title}": artifact for title, artifact in titles.items()}}


def scenarios(facts: dict[str, str]) -> list[dict[str, object]]:
    campaign, session = facts["campaign"], facts["session"]
    preview = lambda source="Second Signal", **extra: {  # noqa: E731
        "op": "preview", "campaign": campaign, "session": session, "source": source, **extra}
    append = lambda **extra: {"op": "append", **extra}  # noqa: E731
    return [
        {"name": "append", "steps": [
            {"op": "context", "campaign": campaign, "session": session},
            preview(session="builder-sequel"),
            preview(campaign="campaign-other"),
            preview(source="Unknown Adventure"),
            preview(source="Repeated Fact"),
            preview(source="Missing Closure"),
            preview(),
            append(expected_revision=-1),
            append(expected_revision=True),
            append(preview_sha256="not-a-digest"),
            append(review={**REVIEW, "reviewed": False}),
            append(review={**REVIEW, "timeline": "sometime"}),
            append(operation_id=""),
            append(expected_revision="next"),
            append(expected_revision_offset=1),
            append(preview_sha256="0" * 64),
            append(),
            append(),
            append(review={**REVIEW, "connection": "Changed request."}),
            append(campaign="campaign-other"),
            preview(),
            {"op": "context", "campaign": campaign, "session": session},
        ]},
        {"name": "stale", "steps": [
            preview(),
            {"op": "message", "session": session, "message": "future",
             "content": {"text": "Years later the crew settles on the relay moon."}},
            append(),
            preview(),
            append(operation_id="append-after-review"),
        ]},
        {"name": "interrupted", "steps": [
            preview(),
            {"op": "interrupt", "campaign": campaign, "attempt": "interrupted"},
            append(),
            preview(),
        ]},
        {"name": "rollback", "steps": [
            preview(),
            {"op": "sql", "sql": "CREATE TRIGGER fail_sequel BEFORE INSERT ON campaign_revisions "
                                 "WHEN NEW.plan_id LIKE 'campaign-sequel-%' BEGIN "
                                 "SELECT RAISE(ABORT, 'controlled sequel failure'); END"},
            append(),
            {"op": "sql", "sql": "DROP TRIGGER fail_sequel"},
            append(),
            append(),
        ]},
    ]


def plain(value: object) -> object:
    """The owner's frozen payloads as JSON values."""
    if isinstance(value, Mapping):
        return {str(key): plain(item) for key, item in value.items()}
    if isinstance(value, Sequence) and not isinstance(value, (str, bytes)):
        return [plain(item) for item in value]
    return value


def run(owner: AuthorityOwner, database: Path, facts: dict[str, str], state: dict[str, object],
        step: dict[str, object]) -> dict[str, object]:
    try:
        if step["op"] == "context":
            value: object = owner.campaign_sequel_context(campaign_id=str(step["campaign"]),
                                                          session_id=str(step["session"]))
        elif step["op"] == "preview":
            source = facts.get(f"source:{step['source']}", "campaign-plan-" + "0" * 24)
            value = owner.preview_campaign_sequel(campaign_id=str(step["campaign"]),
                                                  session_id=str(step["session"]), source_id=source)
            state["preview"] = value
        elif step["op"] == "append":
            preview = state["preview"]
            basis = preview["basis"]  # type: ignore[index]
            request = {
                "campaign_id": basis["campaign_id"], "session_id": basis["session_id"],
                "operation_id": "append-second", "source_id": basis["source_id"],
                "expected_revision": basis["expected_revision"],
                "preview_sha256": preview["preview_sha256"], "review": REVIEW,  # type: ignore[index]
            }
            if "campaign" in step:
                request["campaign_id"] = step["campaign"]
            for key in ("operation_id", "expected_revision", "preview_sha256", "review"):
                if key in step:
                    request[key] = step[key]
            if "expected_revision_offset" in step:
                request["expected_revision"] = basis["expected_revision"] + step["expected_revision_offset"]
            value = owner.append_campaign_sequel(**request)
        elif step["op"] == "message":
            message = owner.append_agent_message(session_id=str(step["session"]), message_id=str(step["message"]),
                                                 kind=SessionMessageKind.TALK, content=step["content"])
            value = {"message_id": message.message_id, "sequence": message.sequence}
        elif step["op"] == "interrupt":
            campaign = str(step["campaign"])
            owner.start_narration_attempt(campaign_id=campaign, attempt_id=str(step["attempt"]),
                                          turn_id=owner.current_open_turn(campaign), cancel=lambda: None)
            owner.emit_narration_token(campaign, str(step["attempt"]), ProseChannel.TALK, "The relay crackles")
            owner.interrupt_narration(campaign, str(step["attempt"]))
            value = None
        else:
            connection = sqlite3.connect(database)
            with connection:
                connection.execute(str(step["sql"]))
            connection.close()
            value = None
    except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
        return {"error": type(error).__name__, "code": getattr(error, "code", None), "message": str(error)}
    return {"ok": plain(value)}


def main() -> None:
    if OUT.exists():
        shutil.rmtree(OUT)
    (OUT / "base").mkdir(parents=True)
    records = []
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        base = Path(scratch) / "base"
        base.mkdir()
        facts = make_base(base)
        for path in sorted(base.rglob("*")):
            relative = path.relative_to(base)
            if path.is_dir() or relative.parts[0] != "campaign-plans" and relative.name != DATABASE:
                continue
            target = OUT / "base" / (str(relative) + ".gz" if relative.name == DATABASE else relative)
            target.parent.mkdir(parents=True, exist_ok=True)
            data = path.read_bytes()
            target.write_bytes(gzip.compress(data, mtime=0) if relative.name == DATABASE else data)
        for scenario in scenarios(facts):
            folder = Path(scratch) / str(scenario["name"])
            shutil.copytree(base, folder, ignore=shutil.ignore_patterns("*-wal", "*-shm"))
            database = folder / DATABASE
            state: dict[str, object] = {}
            runs = []
            with AuthorityOwner.open(database, OWNER, disconnect_grace_seconds=1.0) as owner:
                for step in scenario["steps"]:  # type: ignore[union-attr]
                    runs.append({"step": step, "outcome": run(owner, database, facts, state, step)})
            checkpoint(database)
            (OUT / f"{scenario['name']}.final.sqlite3.gz").write_bytes(
                gzip.compress(database.read_bytes(), mtime=0))
            records.append({"name": scenario["name"], "runs": runs})
    record = {"python": sys.version.split()[0], "owner_id": OWNER, "facts": facts, "scenarios": records}
    (OUT / "campaign_sequel_runs.json").write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode())


if __name__ == "__main__":
    main()
