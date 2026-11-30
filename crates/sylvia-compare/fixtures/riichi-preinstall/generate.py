"""Profiles for the riichi-preinstall owner sessions, built by Python's own install path.

Run with the snapshot's interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-compare/fixtures/riichi-preinstall/generate.py

Each database is what tests/test_bundled_riichi.py builds before it starts the owner:

- `edited-with-setting.sqlite3`, `edited-without-setting.sqlite3`
  (test_startup_preserves_edited_content_and_supplies_a_missing_setting): a user-edited copy of
  the bundled Riichi closure (its metadata label changed, lines appended to the Ruleset's GM
  operating guide and the Setting's world.md), installed as `user-edited-content`, with or
  without its Setting;
- `retained-010.sqlite3` (test_new_presentation_preserves_an_existing_playing_010_campaign): the
  tracked riichi-mahjong 0.1.0 package installed as `saved-010`, and a campaign `riichi` locked
  to it with one game started.

Each is checkpointed into a single file. Reference tooling only; retired with the Python source.
"""

from __future__ import annotations

import io
import sqlite3
import sys
import tempfile
from dataclasses import replace
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path.insert(0, str(ROOT / "src"))
sys.path.insert(0, str(ROOT))

from sylvia_gm.application.authority import AuthorityOwner, CampaignCreate  # noqa: E402
from sylvia_gm.application.bundled_packages import bundled_riichi_archive  # noqa: E402
from sylvia_gm.domain.authority import Participant, ParticipantValidationStatus, WriterRole  # noqa: E402
from sylvia_gm.infrastructure.package_archive import admit_package_archive  # noqa: E402

from tests.test_bundled_riichi import materialize_package_archive, retained_package_drafts  # noqa: E402
from tests.test_riichi_mahjong import Table  # noqa: E402


def settle(database: Path) -> None:
    connection = sqlite3.connect(database)
    connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    connection.execute("PRAGMA journal_mode=DELETE")
    connection.close()


def edited(database: Path, include_setting: bool) -> None:
    with tempfile.TemporaryDirectory() as scratch:
        with AuthorityOwner.open(Path(scratch) / "source.db", "prepare-user-content") as owner:
            original = owner.install_package_archive(
                io.BytesIO(bundled_riichi_archive()), install_id="user-import-original")
            changed = []
            for draft in retained_package_drafts(owner, original.candidate_id, include_setting=include_setting):
                record = {**draft.record, "metadata": {"label": "My retained Riichi content"}}
                payloads = dict(draft.payloads)
                if record["content_kind"] == "ruleset":
                    payloads["prompts/gm-operating-guide.md"] += b"\nKeep my local table guidance.\n"
                else:
                    payloads["world.md"] += b"\nKeep my local club and its story.\n"
                changed.append(replace(draft, record=record, payloads=payloads))
            with materialize_package_archive(tuple(changed)) as materialized:
                archive = materialized.archive.read()
    with AuthorityOwner.open(database, "install-user-content") as owner:
        owner.install_package_archive(io.BytesIO(archive), install_id="user-edited-content")
    settle(database)


def retained_010(database: Path) -> None:
    raw = (ROOT / "rulesets/riichi-mahjong/riichi-mahjong-0.1.0.sylvia-gm-package").read_bytes()
    with admit_package_archive(io.BytesIO(raw)) as admitted:
        rules = next(item for item in admitted.manifests if item.package_id == "pneuma.riichi-mahjong")
        schema = rules.participant_artifacts[0]
    with AuthorityOwner.open(database, "riichi-test") as owner:
        original = owner.install_package_archive(io.BytesIO(raw), install_id="saved-010")
        owner.create_campaign(CampaignCreate(
            campaign_id="riichi", display_name="Retained 0.1.0 match", writer=WriterRole.DM,
            package_lock=original.package_lock, turn_id="turn", participants=(Participant(
                participant_id="you", kind="player", package_id=rules.package_id,
                package_version=rules.version, package_sha256=rules.content_sha256,
                schema_id=schema.schema_id, schema_sha256=schema.schema_sha256,
                validation_status=ParticipantValidationStatus.VALIDATED,
                data={"name": "You", "control": "player"},
            ),),
        ))
        Table(owner).act("start_game", {"player": "you", "match_format": "east_only"})
    settle(database)


def main() -> None:
    for name in ("edited-with-setting.sqlite3", "edited-without-setting.sqlite3", "retained-010.sqlite3"):
        for suffix in ("", "-wal", "-shm"):
            (HERE / (name + suffix)).unlink(missing_ok=True)
    edited(HERE / "edited-with-setting.sqlite3", True)
    edited(HERE / "edited-without-setting.sqlite3", False)
    retained_010(HERE / "retained-010.sqlite3")
    for path in sorted(HERE.glob("*.sqlite3*")):
        print(path.name, path.stat().st_size)


if __name__ == "__main__":
    main()
