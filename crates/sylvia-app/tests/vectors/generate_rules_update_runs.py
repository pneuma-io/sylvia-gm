"""The campaign rules update through Python's owner: `campaign_rules_update_options`,
`preview_campaign_rules_update` and `adopt_campaign_rules_update`.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_rules_update_runs.py

Each scenario has its own base (`rules_update/<scenario>/base.sqlite3.gz`), from the fixtures of
`tests/test_campaign_rules_update.py`:
- `prepared`: the clockwork Ruleset at version 1 and at a version 2 that adds a panel, with two
  campaigns on version 1. Options, two previews, a tampered and a cross-campaign adoption, a
  later open TURN (preview and adoption refused), active work (both refused), a failure before
  the commit, the adoption, its replay and a conflicting replay, options again, the recovery
  preview back to version 1 and its refused adoption, and a stale adoption after a rename;
- `conflicts`: five candidates that each break one contract (a removed panel, a changed panel
  source, a changed tool input, removed prompt content, a renamed panel), each previewed and
  its adoption refused;
- `retained`: a version 2 without the panel adopted, then the compatible return to version 1,
  and the forward adoption replayed;
- `unsafe`: a version 2 whose state schema rejects the saved value (`Saved field`);
- `srd` (`srd_runs.json`, on a base built at test time, `installed_base.py`): a campaign on
  SRD Lite at `0.3.13-test` (one guide line added), whose options install and offer the shipped
  SRD Lite; its preview, adoption and replay;
- `rift` (`rift_runs.json`, the same way): that SRD Lite with the Rift's Severed Lands Setting
  bound to it, so the offer rebinds the campaign's own Setting onto the shipped rules
  (`rules-update-...`) before it is offered;
- `setting`: an owned Campaign Setting snapshot with a character, options with an unrelated
  Ruleset installed, the legacy source's preview, the update's preview, a failure before the
  commit, and the adoption.

An adoption names the preview it uses (`"preview"`), with any fields it overrides; its literal
arguments are recorded in the step. `uuid.uuid4` is seeded, so the identities Python makes at random are the same each run.
Each step records its answer or failure;
`final.sqlite3.gz` is each database after its steps. Reference tooling only.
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
from collections.abc import Callable, Mapping, Sequence
from copy import deepcopy
from dataclasses import replace
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[3]
sys.path.insert(0, str(REPOSITORY / "src"))
sys.path.insert(0, str(REPOSITORY))

# `confirm_new_campaign` names a campaign with `uuid.uuid4()`; seeded, so every run records the
# same identities (the owner never reads their value).
_IDENTITIES = random.Random(20261130)
uuid.uuid4 = lambda: uuid.UUID(int=_IDENTITIES.getrandbits(128), version=4)  # type: ignore[assignment]

from sylvia_gm.application.authority import AuthorityOwner, CampaignCreate  # noqa: E402
from sylvia_gm.application.package_materialization import materialize_package_archive  # noqa: E402
from sylvia_gm.builder._package_snapshots import retained_package_drafts  # noqa: E402
from sylvia_gm.domain.authority import Participant, StateValue, WriterRole  # noqa: E402
from tests import test_campaign_rules_update as rules  # noqa: E402
from tests.test_alpha_f3_package_publication import _clockwork, _install  # noqa: E402

OUT = HERE / "rules_update"
OWNER = "rules-update-test"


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


def prepared(owner: AuthorityOwner) -> dict[str, str]:
    old = _install(owner, (_clockwork("1"),), "old")
    new = _install(owner, (rules.package("2"),), "new")
    rules.campaign(owner, old)
    rules.campaign(owner, old, "other", state=42)
    return {"old": old.candidate_id, "new": new.candidate_id}


CHANGES: list[Callable[[dict, dict], object]] = [
    lambda r, f: r.update(ui_surfaces=[]),
    lambda r, f: r["ui_surfaces"][0].update(source={"kind": "state", "namespace": "clockwork", "key": "different"}),
    lambda r, f: r["tools"][0]["input_schema"]["properties"]["steps"].update(type="string"),
    lambda r, f: r.update(prompt_fragments=[]),
    lambda r, f: r["ui_surfaces"][0].update(title="Renamed panel"),
]


def conflicts(owner: AuthorityOwner) -> dict[str, str]:
    candidates = prepared(owner)
    for index, change in enumerate(CHANGES):
        candidates[f"conflict-{index}"] = _install(owner, (rules.package("bad", change=change),), f"conflict-{index}").candidate_id
    return candidates


def retained(owner: AuthorityOwner) -> dict[str, str]:
    old = _install(owner, (_clockwork("1"),), "old")
    new = _install(owner, (rules.package("2", panel=False),), "new")
    rules.campaign(owner, old)
    return {"old": old.candidate_id, "new": new.candidate_id}


def unsafe(owner: AuthorityOwner) -> dict[str, str]:
    from tests.test_panel_starting_layout import compile_layout, starting_layout

    original = compile_layout(starting_layout()).draft
    record = deepcopy(original.record)
    record["version"] = "2.0.0"
    record["compatibility"]["requires"].append("starting_state_validation.v1")
    record["state_schemas"] = [{"key": "counter", "schema": {"type": "integer"}, "references": []}]
    changed = replace(original, record=record)
    with materialize_package_archive((original,)) as archive:
        old = owner.install_package_archive(archive.archive, install_id="old")
    with materialize_package_archive((changed,)) as archive:
        new = owner.install_package_archive(archive.archive, install_id="new")
    owner.create_campaign(CampaignCreate(
        campaign_id="unsafe", display_name="Synthetic incompatible state", writer=WriterRole.DM,
        package_lock=old.package_lock, turn_id="turn",
        initial_state=(StateValue("example.panel-rules", "counter", "invalid saved type"),),
    ))
    owner.complete_turn("unsafe", "turn")
    return {"old": old.candidate_id, "new": new.candidate_id}


def setting(owner: AuthorityOwner) -> dict[str, str]:
    from tests.test_builder_library import install_character_packages

    seed, _setting_id = install_character_packages(owner)
    current_drafts = retained_package_drafts(owner, seed.candidate_id, include_setting=True)
    with materialize_package_archive(current_drafts) as archive:
        old = owner.install_package_archive(archive.archive, install_id="current-format")
    primary = next(e for e in old.package_lock.entries if e.role.value == "primary")
    manifest = owner._store.exact_package_manifest(primary.package_id, primary.version, primary.sha256)
    schema = manifest.participant_artifacts[0]
    character = Participant(
        participant_id="operator", kind=schema.kind, package_id=primary.package_id,
        package_version=primary.version, package_sha256=primary.sha256, schema_id=schema.schema_id,
        schema_sha256=schema.schema_sha256, data={"name": "Synthetic operator", "callsign": "Relay"},
        validation_status="validated",
    )
    owner.create_campaign(CampaignCreate(
        campaign_id="setting-campaign", display_name="Synthetic owned snapshot", writer=WriterRole.DM,
        package_lock=old.package_lock, turn_id="checkpoint", participants=(character,),
        initial_state=(StateValue(primary.package_id, "state", {"resources": {"charge": 8}}),),
    ))
    owner.complete_turn("setting-campaign", "checkpoint")
    owner.create_campaign(CampaignCreate(
        campaign_id="other-character", display_name="Untouched character campaign", writer=WriterRole.DM,
        package_lock=old.package_lock, turn_id="other-checkpoint", participants=(character,),
    ))
    owner.complete_turn("other-character", "other-checkpoint")
    drafts = retained_package_drafts(owner, old.candidate_id, include_setting=True)
    updated = []
    for draft in drafts:
        record = deepcopy(draft.record)
        record["version"] = "2.0.0"
        for dependency in record["dependencies"]:
            dependency["version"] = "2.0.0"
        updated.append(replace(draft, record=record))
    with materialize_package_archive(tuple(updated)) as archive:
        new = owner.install_package_archive(archive.archive, install_id="setting-new")
    unrelated = _install(owner, (_clockwork("9"),), "unrelated")
    return {"seed": seed.candidate_id, "old": old.candidate_id, "new": new.candidate_id,
            "unrelated": unrelated.candidate_id}


def object_panel(version: str, change: Callable[[dict], object] | None = None,
                 tool: Callable[[dict], object] | None = None) -> tuple[dict, dict]:
    """`_panel_manifest`'s package: the clockwork panel on an object source, then `change`."""
    def edit(record: dict, _files: dict) -> None:
        surface = record["ui_surfaces"][0]
        surface["source"] = deepcopy(rules.OBJECT_SOURCE)
        if change:
            change(surface)
        if tool:
            tool(record["tools"][0]["input_schema"])
    return rules.package(version, panel=False, change=edit)


PANEL_CHANGES: list[tuple[str, Callable[[dict], object] | None, Callable[[dict], object] | None]] = [
    ("added-field", rules._add_field, None),
    ("guidance", None, lambda schema: schema["properties"]["steps"].update(description="How many ticks to advance.")),
    ("exposure", None, lambda schema: schema.update({"x-sylvia-gm-exposure": {"mode": "always"}})),
    ("aliases-invalid", None, lambda schema: schema["properties"]["steps"].update({"x-sylvia-gm-value-aliases": {"one": 1}})),
    ("removed-field", lambda s: s["source"]["fields"].pop("progress"), None),
    ("changed-field", lambda s: s["source"]["fields"]["progress"].update(key="counter"), None),
    ("changed-kind", rules._keyed_values, None),
    ("renderer", lambda s: (rules._add_field(s), s.update(renderer="unit_list")), None),
    ("title", lambda s: (rules._add_field(s), s.update(title="Renamed")), None),
    ("narrowed-placement", lambda s: (rules._add_field(s), s.update(allowed_placements=["docked"])), None),
]


def reviewed(owner: AuthorityOwner) -> dict[str, str]:
    old = _install(owner, (object_panel("1"),), "old")
    rules.campaign(owner, old)
    candidates = {"old": old.candidate_id}
    for name, change, tool in PANEL_CHANGES:
        candidates[name] = _install(owner, (object_panel(f"2-{name}", change, tool),), name).candidate_id
    return candidates


REMOVALS = ["fact", "fact-source", "fact-audience", "content", "link"]


def plan(owner: AuthorityOwner) -> dict[str, str]:
    """`tests/test_campaign_rules_update_bindings.py`'s `plan_setup` (a campaign confirmed and
    finalized with an accepted structured Plan bound to its Ruleset and Setting), then the five
    removal variants of `test_structured_content_removals_explain_conflicts_and_retain_exact_authority`."""
    import json as _json

    from sylvia_gm.domain.campaign_plan import CAMPAIGN_PLAN_FORMAT_VERSION
    from sylvia_gm.domain.package_library import CAMPAIGN_SETTING_KNOWLEDGE_PATH, canonical_json_bytes
    from tests.test_builder_library import install_character_packages
    from tests.test_campaign_rules_update_bindings import install_variant

    seed, setting_id = install_character_packages(owner)
    drafts = retained_package_drafts(owner, seed.candidate_id, include_setting=True)

    def add_references(record: dict, payloads: dict) -> None:
        path = "rules/guide.md" if record["role"] == "primary" else CAMPAIGN_SETTING_KNOWLEDGE_PATH
        if record["role"] == "primary":
            payloads[path] = b"# Signal guide\n\nSynthetic retained reference.\n"
        else:
            payloads[path] = canonical_json_bytes({
                "format_id": "sylvia-gm-campaign-setting-knowledge", "format_version": 1,
                "facts": [{"id": "relay.lamp", "fact": "The relay has a blue lamp.", "known_by": [],
                           "source_path": "locations/relay.md"}],
                "private_references": [],
            })
        declarations = _json.loads(payloads[record["content_declarations"]])
        links = declarations["inclusions"][0]["links"]["artifacts"]
        links.append(path)
        links.sort()
        payloads[record["content_declarations"]] = canonical_json_bytes(declarations)

    old = install_variant(owner, drafts, "1.0.0", change=add_references)
    primary = next(e for e in old.package_lock.entries if e.role.value == "primary")
    setting_entry = next(e for e in old.package_lock.entries if e.package_id == setting_id)
    state = {"resources": {"charge": 8}}
    confirmation = owner.confirm_new_campaign(
        operation_id="confirm", display_name="Synthetic accepted Plan", package_lock=old.package_lock,
        turn_id="construction", package_candidate_id=old.candidate_id, builder_session_id="builder",
        builder_provider_id="fixture", builder_model_id="fixture", participants=(),
        initial_state=(StateValue(primary.package_id, "state", state),),
    )
    campaign_id = confirmation.campaign_id
    owner.begin_campaign_construction(operation_id="begin", campaign_id=campaign_id, lane="quick_start",
                                      expected_revision=0, canonical_input={"premise": "Disposable reference fixture"})
    lock = owner.current_package_lock(campaign_id)
    owner.finalize_campaign_construction(
        campaign_id=campaign_id, dm_provider_id="fixture", dm_model_id="fixture",
        plan_artifact_text="# Synthetic accepted Plan", model_guidance_override=True,
        structured_plan={
            "format_id": "sylvia-gm-campaign-plan", "format_version": CAMPAIGN_PLAN_FORMAT_VERSION,
            "bindings": {
                "ruleset": {"id": primary.package_id, "version": primary.version, "content_sha256": primary.sha256},
                "campaign_setting": {"id": setting_entry.package_id, "version": setting_entry.version,
                                     "content_sha256": setting_entry.sha256},
                "package_closure_sha256": lock.closure_sha256,
            },
            "initial_state": {"mechanics": [{"namespace": primary.package_id, "key": "state", "value": state}]},
        },
    )
    for turn, status in owner.snapshot(campaign_id).turns.items():
        if status.value == "open":
            owner.complete_turn(campaign_id, turn)
    original = retained_package_drafts(owner, old.candidate_id, include_setting=True)
    new = install_variant(owner, original, "2.0.0")
    candidates = {"campaign": campaign_id, "old": old.candidate_id, "new": new.candidate_id}
    for index, removed in enumerate(REMOVALS):
        def remove(record: dict, payloads: dict, removed: str = removed) -> None:
            if record["role"] == "primary":
                return
            if removed.startswith("fact"):
                data = _json.loads(payloads[CAMPAIGN_SETTING_KNOWLEDGE_PATH])
                if removed == "fact":
                    data["facts"] = []
                elif removed == "fact-source":
                    data["facts"][0]["source_path"] = "characters/operator.md"
                else:
                    data["facts"][0]["known_by"] = ["public"]
                payloads[CAMPAIGN_SETTING_KNOWLEDGE_PATH] = canonical_json_bytes(data)
            else:
                path = record["content_declarations"]
                data = _json.loads(payloads[path])
                if removed == "content":
                    data["inclusions"][0]["id"] = "replacement-setting"
                else:
                    replacement = deepcopy(data["inclusions"][0])
                    replacement["id"] = "replacement-reference"
                    replacement["links"]["artifacts"] = ["characters/operator.md"]
                    data["inclusions"][0]["links"]["artifacts"].remove("characters/operator.md")
                    data["inclusions"].append(replacement)
                    data["inclusions"].sort(key=lambda item: item["id"])
                payloads[path] = canonical_json_bytes(data)

        candidates[removed] = install_variant(owner, original, f"3.0.{index}", change=remove).candidate_id
    return candidates


def preview(campaign: str, candidate: str, save: str | None = None) -> dict[str, object]:
    return {"op": "preview", "campaign": campaign, "candidate": candidate, **({"save": save} if save else {})}


def adopt(name: str, activation_id: str, **overrides: object) -> dict[str, object]:
    return {"op": "adopt", "preview": name, "activation_id": activation_id, **overrides}


SCENARIOS: dict[str, tuple[Callable[[AuthorityOwner], dict[str, str]], list[dict[str, object]]]] = {
    "prepared": (prepared, [
        {"op": "options", "campaign": "running"},
        preview("running", "new", "reviewed"),
        preview("running", "new"),
        adopt("reviewed", "adopt-tampered", confirmation="0" * 64),
        adopt("reviewed", "adopt-short", confirmation="abc"),
        adopt("reviewed", "adopt-cross", campaign_id="other", lock_of="other"),
        {"op": "open_turn", "campaign": "running", "turn": "later-turn"},
        preview("running", "new"),
        adopt("reviewed", "adopt-open-turn"),
        {"op": "complete_turn", "campaign": "running", "turn": "later-turn"},
        {"op": "preview", "campaign": "running", "candidate": "new", "holding_work": "running"},
        adopt("reviewed", "adopt-while-working", holding_work="running"),
        adopt("reviewed", "adopt-reviewed", fault="before"),
        adopt("reviewed", "adopt-reviewed"),
        adopt("reviewed", "adopt-reviewed"),
        adopt("reviewed", "adopt-reviewed", confirmation="f" * 64),
        {"op": "options", "campaign": "running"},
        preview("running", "old", "recovery"),
        adopt("recovery", "return-to-old"),
        preview("other", "new", "other"),
        {"op": "rename", "campaign": "other", "operation_id": "rename", "expected_revision": 0,
         "display_name": "Still the same progress"},
        adopt("other", "adopt-after-rename"),
        preview("running", "missing-candidate"),
    ]),
    "conflicts": (conflicts, [
        step
        for index in range(len(CHANGES))
        for step in (preview("running", f"conflict-{index}", f"conflict-{index}"),
                     adopt(f"conflict-{index}", f"adopt-conflict-{index}"))
    ]),
    "retained": (retained, [
        preview("running", "new", "forward"),
        adopt("forward", "forward"),
        preview("running", "old", "recovery"),
        adopt("recovery", "return-with-current-progress"),
        adopt("forward", "forward"),
        {"op": "options", "campaign": "running"},
    ]),
    "reviewed": (reviewed, [
        step
        for name, _, _ in PANEL_CHANGES
        for step in (preview("running", name, name), adopt(name, f"adopt-{name}"))
    ]),
    "plan": (plan, [
        {"op": "options", "campaign": "campaign"},
        *[step for removed in REMOVALS
          for step in (preview("campaign", removed, removed), adopt(removed, f"adopt-{removed}"))],
        preview("campaign", "new", "update"),
        adopt("update", "adopt-update"),
        adopt("update", "adopt-update"),
    ]),
    "unsafe": (unsafe, [
        preview("unsafe", "new", "unsafe"),
        adopt("unsafe", "adopt-unsafe"),
    ]),
    "setting": (setting, [
        {"op": "options", "campaign": "setting-campaign"},
        preview("setting-campaign", "seed"),
        preview("setting-campaign", "new", "update"),
        adopt("update", "adopt-reviewed", fault="before"),
        adopt("update", "adopt-reviewed"),
        {"op": "options", "campaign": "other-character"},
    ]),
}


def run(owner: AuthorityOwner, step: dict[str, object], candidates: dict[str, str],
        previews: dict[str, Mapping[str, object]]) -> dict[str, object]:
    store = owner._store
    op = step["op"]
    if step.get("campaign") == "campaign":
        step["campaign"] = candidates["campaign"]
    try:
        if op == "options":
            return {"ok": plain(owner.campaign_rules_update_options(str(step["campaign"])))}
        if op == "open_turn":
            owner.open_turn(str(step["campaign"]), str(step["turn"]))
            return {"ok": None}
        if op == "complete_turn":
            owner.complete_turn(str(step["campaign"]), str(step["turn"]))
            return {"ok": None}
        if op == "rename":
            result = owner.rename_campaign(operation_id=str(step["operation_id"]), campaign_id=str(step["campaign"]),
                                           expected_revision=int(step["expected_revision"]),  # type: ignore[arg-type]
                                           display_name=str(step["display_name"]))
            return {"ok": plain(result)}
        if op == "preview":
            candidate = candidates.get(str(step["candidate"]), str(step["candidate"]))
            step["candidate"] = candidate
            if step.get("holding_work"):
                with owner._campaign_work(str(step["holding_work"])):
                    value = owner.preview_campaign_rules_update(str(step["campaign"]), candidate)
            else:
                value = owner.preview_campaign_rules_update(str(step["campaign"]), candidate)
            if step.get("save"):
                previews[str(step["save"])] = value
            return {"ok": plain(value)}
        if op == "adopt":
            reviewed = previews[str(step.pop("preview"))]
            arguments = {key: reviewed[key] for key in
                         ("campaign_id", "candidate_id", "expected_revision", "expected_lock_id", "confirmation")}
            for key in ("campaign_id", "confirmation"):
                if key in step:
                    arguments[key] = step.pop(key)
            if "lock_of" in step:
                arguments["expected_lock_id"] = owner.current_package_lock(str(step.pop("lock_of"))).lock_id
            step.update(arguments)
            keywords = {**arguments, "activation_id": step["activation_id"]}
            if step.get("fault") == "before":
                store._before_activation_commit = lambda: (_ for _ in ()).throw(RuntimeError("precommit failed"))  # type: ignore[method-assign]
            try:
                if step.get("holding_work"):
                    with owner._campaign_work(str(step["holding_work"])):
                        result = owner.adopt_campaign_rules_update(**keywords)  # type: ignore[arg-type]
                else:
                    result = owner.adopt_campaign_rules_update(**keywords)  # type: ignore[arg-type]
            finally:
                store.__dict__.pop("_before_activation_commit", None)
            return {"ok": plain(result)}
        raise AssertionError(f"unknown op {op}")
    except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
        return {"error": type(error).__name__, "code": getattr(error, "code", None), "message": str(error)}


def checkpoint(database: Path) -> None:
    connection = sqlite3.connect(database)
    connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    connection.close()


# ---- `srd`: a campaign on an older SRD Lite, offered the shipped SRD Lite (`installed_base`). ----

SRD_GUIDE = "prompts/gm-operating-guide.md"
SRD_VERSION = "0.3.13-test"
SRD_CLARIFICATION = b"\nSynthetic additive clarification.\n"


def srd_variant_archive(rift: bool) -> bytes:
    """`test_actual_lite_snapshot_additive_update_preserves_saved_mechanics`'s changed snapshot:
    the bundled SRD Lite drafts (with the Rift's Severed Lands Setting when `rift`) with the
    primary at `SRD_VERSION` and one guide line added, the Setting bound to that version."""
    from sylvia_gm.application.bundled_packages import _rift_drafts, _srd_drafts

    drafts = list(_rift_drafts() if rift else _srd_drafts())
    for index, draft in enumerate(drafts):
        if draft.record["role"] == "primary":
            drafts[index] = replace(
                draft,
                record={**draft.record, "version": SRD_VERSION},
                payloads={**draft.payloads, SRD_GUIDE: draft.payloads[SRD_GUIDE] + SRD_CLARIFICATION},
            )
        elif any(item.get("kind") == "ruleset_snapshot" for item in draft.record.get("dependencies", [])):
            record = deepcopy(draft.record)
            for item in record["dependencies"]:
                if item.get("kind") == "ruleset_snapshot":
                    item["version"] = SRD_VERSION
            drafts[index] = replace(draft, record=record)
    with materialize_package_archive(tuple(drafts)) as archive:
        archive.archive.seek(0)
        return archive.archive.read()


def srd_setup(owner: AuthorityOwner) -> None:
    old = owner.package_candidates()[0]
    manifest = next(e for e in old.package_lock.entries if e.role.value == "primary")
    owner.create_campaign(CampaignCreate(
        campaign_id="lite", display_name="Synthetic Lite", writer=WriterRole.DM,
        package_lock=old.package_lock, turn_id="checkpoint",
        initial_state=(
            StateValue(manifest.package_id, "state", {
                "chapter": 3,
                "advancement": {"method": "fixed", "starting_level": 1, "maximum_level": 1,
                                "recipients": "whole_party", "timing": "No advancement awards.",
                                "allocation": "No advancement awards."},
            }),
            StateValue(manifest.package_id, "entities", {}),
            StateValue(manifest.package_id, "combat", {}),
        ),
    ))
    owner.complete_turn("lite", "checkpoint")


SRD_STEPS: list[dict[str, object]] = [
    {"op": "options", "campaign": "lite", "save_candidates": True},
    preview("lite", "offered", "update"),
    adopt("update", "adopt-shipped"),
    adopt("update", "adopt-shipped"),
    {"op": "options", "campaign": "lite"},
]


def srd(rift: bool) -> None:
    import io
    import shutil

    sys.path.insert(0, str(HERE))
    import installed_base

    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
        database = Path(scratch) / "srd.sqlite3"
        installed_base.seed_copy(database)
        with AuthorityOwner.open(database, OWNER) as owner:
            owner.install_package_archive(io.BytesIO(srd_variant_archive(rift)), install_id="lite-old")
        installed_base.checkpoint(database)
        digests = installed_base.table_digests(database)
        installed = Path(scratch) / "srd-installed.sqlite3"
        shutil.copyfile(database, installed)
        with AuthorityOwner.open(database, OWNER) as owner:
            srd_setup(owner)
        installed_base.checkpoint(database)
        setup_rows = installed_base.changed_rows(installed, database)
        steps = [dict(step) for step in SRD_STEPS]
        previews: dict[str, Mapping[str, object]] = {}
        candidates: dict[str, str] = {}
        runs = []
        with AuthorityOwner.open(database, OWNER) as owner:
            for step in steps:
                save = step.pop("save_candidates", False)
                outcome = run(owner, step, candidates, previews)
                if save:
                    candidates["offered"] = outcome["ok"]["candidates"][0]["candidate_id"]  # type: ignore[index]
                runs.append({"step": step, "outcome": outcome})
        installed_base.checkpoint(database)
        final_digests = installed_base.table_digests(database)
    record = {"python": sys.version.split()[0], "owner_id": OWNER, "install_id": "lite-old", "rift": rift,
              "variant": {"guide": SRD_GUIDE, "version": SRD_VERSION,
                          "clarification": SRD_CLARIFICATION.decode("ascii")},
              "installed_table_digests": digests, "setup_tables": setup_rows, "runs": runs,
              "final_table_digests": final_digests}
    (OUT / ("rift_runs.json" if rift else "srd_runs.json")).write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))


def main() -> None:
    OUT.mkdir(exist_ok=True)
    scenarios = []
    for name, (setup, steps) in SCENARIOS.items():
        folder = OUT / name
        folder.mkdir(exist_ok=True)
        steps = [dict(step) for step in steps]
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
            database = Path(scratch) / "authority.sqlite3"
            with AuthorityOwner.open(database, OWNER) as owner:
                candidates = setup(owner)
            checkpoint(database)
            (folder / "base.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
            previews: dict[str, Mapping[str, object]] = {}
            with AuthorityOwner.open(database, OWNER) as owner:
                runs = [{"step": step, "outcome": run(owner, step, candidates, previews)} for step in steps]
            checkpoint(database)
            (folder / "final.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
        scenarios.append({"name": name, "runs": runs})
    record = {"python": sys.version.split()[0], "owner_id": OWNER, "scenarios": scenarios}
    (OUT / "rules_update_runs.json").write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))
    srd(rift=False)
    srd(rift=True)


if __name__ == "__main__":
    main()
