"""Campaign panels that `campaign_panel_runs.json` does not reach, through Python's owner (lane 1 test
audit, `docs/rust-port/test-audit/lane-1.md`, gaps AB and Y), beside
`generate_campaign_panel_runs.py`, whose `run` this reuses; its own scenarios and files stay as
they are.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-app/tests/vectors/generate_audit_campaign_panel_runs.py

Each scenario has its own base (`audit_campaign_panels/<scenario>/base.sqlite3.gz`); the steps run on
the reopened database, as the tests read the projection after a restart:
- `layout` (`tests/test_panel_starting_layout.py`): the Ruleset-authored starting layout's package
  in a campaign; its panels with the retained layout and its known panels;
- `mechanical`, `mechanical-unavailable` (`tests/test_mechanical_inventory.py`): the package whose
  `use_supply` mechanic owns the inventory, with three supplies, and with the mechanic held back by
  a state predicate; neither projects the fallback inventory panel.

Each step records its answer or failure; `final.sqlite3.gz` is each database after its steps.
Reference tooling only.
"""

from __future__ import annotations

import gzip
import json
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import generate_campaign_panel_runs as base  # noqa: E402  (import paths)

from sylvia_gm.application.authority import AuthorityOwner, CampaignCreate  # noqa: E402
from sylvia_gm.application.package_materialization import materialize_package_archive  # noqa: E402
from sylvia_gm.domain.authority import StateValue, WriterRole  # noqa: E402

OUT = HERE / "audit_campaign_panels"
PACKAGE = "example.panel-rules"


def install(owner: AuthorityOwner, draft) -> object:
    with materialize_package_archive((draft,)) as artifact:
        return owner.install_package_archive(artifact.archive, install_id="rules")


def layout(owner: AuthorityOwner) -> None:
    from tests.test_panel_starting_layout import compile_layout, starting_layout

    candidate = install(owner, compile_layout(starting_layout()).draft)
    owner.create_campaign(CampaignCreate(
        campaign_id="layout-campaign", display_name="Layouts", writer=WriterRole.DM,
        package_lock=candidate.package_lock, turn_id="turn",
        initial_state=(StateValue(PACKAGE, "party", {"count": 2}),)))


def mechanical(unavailable: bool):
    def setup(owner: AuthorityOwner) -> None:
        import tests.test_mechanical_inventory as fixture

        draft = fixture.draft._get_wrapped_function()()
        if unavailable:
            draft.record["tools"][0]["state_predicates"] = [
                {"namespace": PACKAGE, "key": "can_use_supply", "equals": True}]
        candidate = install(owner, draft)
        owner.create_campaign(CampaignCreate(
            campaign_id="inventory", display_name="Mechanical inventory", writer=WriterRole.DM,
            package_lock=candidate.package_lock, turn_id="play",
            initial_state=((StateValue(PACKAGE, "can_use_supply", False),) if unavailable
                           else (StateValue(PACKAGE, "state", {"supplies": 3}),))))
    return setup


SCENARIOS = {
    "layout": (layout, [{"op": "panels", "campaign": "layout-campaign"}]),
    "mechanical": (mechanical(False), [{"op": "panels", "campaign": "inventory"}]),
    "mechanical-unavailable": (mechanical(True), [{"op": "panels", "campaign": "inventory"}]),
}


def main() -> None:
    OUT.mkdir(exist_ok=True)
    scenarios = []
    for name, (setup, steps) in SCENARIOS.items():
        folder = OUT / name
        folder.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
            database = Path(scratch) / "authority.sqlite3"
            with AuthorityOwner.open(database, base.OWNER) as owner:
                setup(owner)
            base.checkpoint(database)
            (folder / "base.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
            with AuthorityOwner.open(database, base.OWNER) as owner:
                runs = [{"step": step, "outcome": base.run(owner, step)} for step in steps]
            base.checkpoint(database)
            (folder / "final.sqlite3.gz").write_bytes(gzip.compress(database.read_bytes(), mtime=0))
        scenarios.append({"name": name, "runs": runs})
    record = {"python": sys.version.split()[0], "owner_id": base.OWNER, "scenarios": scenarios}
    (OUT / "audit_campaign_panel_runs.json").write_bytes(
        (json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
