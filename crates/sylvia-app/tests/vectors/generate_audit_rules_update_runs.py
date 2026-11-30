"""Rules-update situations of `tests/test_gm_hotfix_upgrade.py` through Python's owner (lane 1 test
audit, `docs/rust-port/test-audit/lane-1.md`, gap U), beside `generate_rules_update_runs.py`
whose steps, `run` and fixtures this reuses; its own scenarios and files stay as they are.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_audit_rules_update_runs.py

Each scenario has its own base (`audit_rules_update/<scenario>/base.sqlite3.gz`):
- `retire-literal`, `retire-conditional`, `retire-later`: the clockwork counter's `advance` tool
  removed in a version 1.0.1 whose previous `advance` began with a literal `false` requirement,
  a conditional one, or a later one; only the initial literal false retires the admitted
  contract (`retired_unavailable_actions`), so only its preview is compatible and its adoption
  applies;
- `queue`: the prepared clockwork campaign with a GM session; a reviewed preview, then a saved
  pending action-sequence queue, which makes a fresh preview incompatible and refuses the
  reviewed adoption without rewriting the queue; the queue cleared, then compatible again;
- `input-changes`: the prepared campaign offered versions whose `advance` input changes only its
  choices (`changed_input_choices`), only its guidance (`changed_model_guidance`), its type, a
  bound, a default or its requirement, each previewed;
- `input-choices`: a tool with a string `mode` input offered a version whose `mode` gains a
  model-required enum, and one with the enum on offered a version without it, each
  `changed_input_choices`.

- `published-<origin>` (`tests/test_gm_hotfix_upgrade.py::
  test_retained_campaign_reviews_adopts_heals_and_reopens_without_losing_state`): the starter
  Cleric's save on each published Lite closure (Alpha4, Alpha5, the integration build, 0.3.23 to
  0.3.26 and 0.3.28, the public fixtures under `tests/fixtures/`), with a Campaign File memory and
  scene and its turn completed, and the current bundled Lite installed: the options, the preview,
  the adoption and its replay, the options again, the reverse preview (refused), and the panels.
An `append` step appends one evidence message to a session; a `panels` step reads the campaign's
panels. Each step records its answer or
failure; `final.sqlite3.gz` is each database after its steps. Reference tooling only.
"""

from __future__ import annotations

import gzip
import io
import json
import sys
import tempfile
import zipfile
from collections.abc import Mapping
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import generate_rules_update_runs as base  # noqa: E402  (seeds uuid4 and the import paths)
import yaml  # noqa: E402

from sylvia_gm.application.authority import AuthorityOwner, CampaignCreate  # noqa: E402
from sylvia_gm.application.package_runtime import PACKAGE_RUNTIME_PATH  # noqa: E402
from sylvia_gm.domain.authority import StateValue, WriterRole  # noqa: E402
from sylvia_gm.domain.package_library import content_root_for_record  # noqa: E402
from sylvia_gm.domain.session import SessionMessageKind  # noqa: E402
from tests import test_campaign_rules_update as rules  # noqa: E402
from tests.test_alpha_f3_package_execution import _archive, _runtime_yaml  # noqa: E402
from tests.test_alpha_f3_package_publication import _clockwork, _file, _install  # noqa: E402

OUT = HERE / "audit_rules_update"


def retirement(refusal: str):
    """`test_only_an_initial_literal_false_can_retire_an_admitted_contract`'s two versions."""

    def setup(owner: AuthorityOwner) -> dict[str, str]:
        runtime = yaml.safe_load(_runtime_yaml())
        original = runtime["tools"]["advance"]["effects"]
        check = {"require": {"condition": "false" if refusal != "conditional" else "steps == 2",
                             "error": "This action is unavailable."}}
        runtime["tools"]["advance"]["effects"] = [original[0], check] if refusal == "later" else [check, *original]
        raw = _archive(runtime_bytes=yaml.safe_dump(runtime).encode())
        with zipfile.ZipFile(io.BytesIO(raw)) as archive:
            record = json.loads(archive.read("manifest.json"))["packages"][0]
            files = {f["path"]: archive.read(f"packages/{record['id']}/{f['path']}") for f in record["files"]}
        runtime["tools"].pop("advance")
        files[PACKAGE_RUNTIME_PATH] = yaml.safe_dump(runtime).encode()
        record.update(version="1.0.1", tools=[], files=[_file(p, v) for p, v in sorted(files.items())])
        record["content_sha256"] = content_root_for_record(record)
        old = owner.install_package_archive(io.BytesIO(raw), install_id="before")
        new = _install(owner, ((record, files),), "after")
        owner.create_campaign(CampaignCreate(
            campaign_id="retained", display_name="Retained counter", writer=WriterRole.DM,
            package_lock=old.package_lock, turn_id="checkpoint",
            initial_state=(StateValue("synthetic.clockwork", "state", {"counter": 9, "bonus": 2}),)))
        owner.complete_turn("retained", "checkpoint")
        return {"old": old.candidate_id, "new": new.candidate_id}

    return setup


def queue(owner: AuthorityOwner) -> dict[str, str]:
    candidates = base.prepared(owner)
    owner.create_agent_session(campaign_id="running", session_id="queue-gm", role=WriterRole.DM,
                               provider_id="fixture", model_id="fixture")
    return candidates


QUEUE = {"kind": "action_sequence", "sequence_id": "retained-queue",
         "steps": [{"step_id": "future", "status": "pending"}]}

INPUT_CHANGES = {
    "choices": {"enum": [1, 2, 3], "x-sylvia-gm-model-required": True},
    "guidance": {"description": "Advance by the actual scene's steps."},
    "type": {"type": "string"},
    "bound": {"maximum": 2},
    "default": {"default": 1},
}


def input_changes(owner: AuthorityOwner) -> dict[str, str]:
    candidates = base.prepared(owner)
    for name, change in INPUT_CHANGES.items():
        def edit(record, _files, change=change):
            record["tools"][0]["input_schema"]["properties"]["steps"].update(change)
        candidates[name] = _install(owner, (rules.package("2", change=edit),), f"input-{name}").candidate_id

    def optional(record, _files):
        record["tools"][0]["input_schema"]["required"] = []
    candidates["optional"] = _install(owner, (rules.package("2", change=optional),), "input-optional").candidate_id
    return candidates


def mode(choices: bool):
    """The clockwork tool with a string `mode` input; with `choices`, a model-required enum."""

    def edit(record, _files):
        schema = record["tools"][0]["input_schema"]
        schema["properties"]["mode"] = {"type": "string", **(
            {"enum": ["quick", "careful"], "x-sylvia-gm-model-required": True} if choices else {})}
    return edit


def input_choices(owner: AuthorityOwner) -> dict[str, str]:
    """`test_reviewed_input_changes_keep_authority_and_executable_schema_fences`' string choices,
    added and removed."""
    plain = _install(owner, (rules.package("1", change=mode(False)),), "mode-plain")
    chosen = _install(owner, (rules.package("2", change=mode(True)),), "mode-choices")
    rules.campaign(owner, plain)
    rules.campaign(owner, chosen, "chosen")
    later = _install(owner, (rules.package("3", change=mode(False)),), "mode-plain-again")
    return {"chosen": chosen.candidate_id, "later": later.candidate_id}


def append(message_id: str, content: dict) -> dict[str, object]:
    return {"op": "append", "session": "queue-gm", "message_id": message_id, "content": content}


PUBLISHED = ["alpha4", "alpha5", "integration", "lite-0.3.23", "lite-0.3.24", "lite-0.3.25", "lite-0.3.26",
             "lite-0.3.28"]


def published(origin: str):
    """The test's save on a published closure, then the current bundled Lite installed."""
    from sylvia_gm.application.bundled_packages import bundled_srd_archive
    from tests.test_gm_memory_casting_hotfix import create_cleric_save

    filename = origin if origin.startswith("lite-") else f"{origin}-lite"
    archive = (base.REPOSITORY / f"tests/fixtures/{filename}.sylvia-gm-package").read_bytes()

    def setup(owner: AuthorityOwner) -> dict[str, str]:
        owner.append_agent_message(session_id="gm", message_id="upgrade-basis", kind=SessionMessageKind.USER,
                                   content={"text": "Remember the established scene."})
        owner.update_campaign_file(
            session_id="gm", update_id="saved-before-upgrade", turn_id="casting-turn",
            basis_message_ids=("upgrade-basis",),
            updates=({"operation": "record_memory", "fact_id": "retained", "category": "continuity",
                      "text": "The north bell rings in pairs.", "visibility": "player_known", "known_by": ["hero"]},
                     {"operation": "update_scene", "location_id": "north-belfry",
                      "summary": "Waiting under the bronze bell."}))
        owner.complete_turn("casting", "casting-turn")
        # As the test: the current Lite is installed for the origins it names, and the update
        # reviewed is the first candidate the owner offers.
        if origin in {"integration", "lite-0.3.23", "lite-0.3.24", "lite-0.3.25", "lite-0.3.26", "lite-0.3.28"}:
            owner.install_package_archive(io.BytesIO(bundled_srd_archive()), install_id="startup-current")
        offered = owner.campaign_rules_update_options("casting")["candidates"][0]["candidate_id"]
        return {"current": offered, "old": "candidate-starter"}

    setup.prepare = lambda database: create_cleric_save(database, archive)  # type: ignore[attr-defined]
    return setup


def panels(campaign: str) -> dict[str, object]:
    return {"op": "panels", "campaign": campaign}


SCENARIOS = {
    **{f"retire-{refusal}": (retirement(refusal), [base.preview("retained", "new", "review"),
                                                   base.adopt("review", "adopt-retire")])
       for refusal in ("literal", "conditional", "later")},
    "queue": (queue, [
        base.preview("running", "new", "reviewed"),
        append("queue-before-update", QUEUE),
        base.preview("running", "new"),
        base.adopt("reviewed", "adopt-with-queue"),
        append("queue-cleared", {**QUEUE, "steps": []}),
        base.preview("running", "new", "cleared"),
        base.adopt("cleared", "adopt-after-queue"),
    ]),
    "input-choices": (input_choices, [base.preview("running", "chosen", "chosen"),
                                      base.preview("chosen", "later", "later")]),
    "input-changes": (input_changes, [base.preview("running", name, name) for name in [*INPUT_CHANGES, "optional"]]),
    **{f"published-{origin}": (published(origin), [
        {"op": "options", "campaign": "casting"},
        base.preview("casting", "current", "hotfix"),
        base.adopt("hotfix", "adopt-hotfix"),
        base.adopt("hotfix", "adopt-hotfix"),
        {"op": "options", "campaign": "casting"},
        base.preview("casting", "old"),
        panels("casting"),
    ]) for origin in PUBLISHED},
}


def run(owner: AuthorityOwner, step: dict, candidates: dict[str, str], previews: dict) -> dict[str, object]:
    if step["op"] == "append":
        try:
            owner.append_agent_message(session_id=step["session"], message_id=step["message_id"],
                                       kind=SessionMessageKind.EVIDENCE, content=step["content"])
        except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
            return {"error": type(error).__name__, "code": getattr(error, "code", None), "message": str(error)}
        return {"ok": None}
    if step["op"] == "panels":
        try:
            return {"ok": base.plain(owner.campaign_panels(step["campaign"]))}
        except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
            return {"error": type(error).__name__, "code": getattr(error, "code", None), "message": str(error)}
    return base.run(owner, step, candidates, previews)


def main() -> None:
    OUT.mkdir(exist_ok=True)
    scenarios = []
    for name, (setup, steps) in SCENARIOS.items():
        folder = OUT / name
        folder.mkdir(exist_ok=True)
        steps = [dict(step) for step in steps]
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
            database = Path(scratch) / "authority.sqlite3"
            if hasattr(setup, "prepare"):
                setup.prepare(database)
            with AuthorityOwner.open(database, base.OWNER) as owner:
                candidates = setup(owner)
            base.checkpoint(database)
            (folder / "base.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
            previews: dict[str, Mapping[str, object]] = {}
            with AuthorityOwner.open(database, base.OWNER) as owner:
                runs = [{"step": step, "outcome": run(owner, step, candidates, previews)} for step in steps]
            base.checkpoint(database)
            (folder / "final.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
        scenarios.append({"name": name, "runs": runs})
    record = {"python": sys.version.split()[0], "owner_id": base.OWNER, "scenarios": scenarios}
    (OUT / "audit_rules_update_runs.json").write_bytes(
        (json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
