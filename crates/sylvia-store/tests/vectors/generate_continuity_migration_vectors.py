"""Schema 9's continuity migration over legacy DM evidence, on
`test_campaign_continuity_migration_materializes_legacy_session_evidence`'s own fixture.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I -B crates/sylvia-store/tests/vectors/generate_continuity_migration_vectors.py

The fixture is the test's minimal legacy schema in memory: a campaign at revision 7, an accepted
Campaign Plan with a starting location and a fact, and a DM session whose evidence holds a scene,
a memory and a secret reveal. `sqlite_continuity.apply_migration` runs inside `BEGIN IMMEDIATE`;
the record is the setup (each statement with its parameters), every table's rows after the
migration, and Python's `read_view` of the campaign (scene, fact ids, reveals) as the test checks
it. It writes `continuity_migration.json`; `tests/continuity_migration.rs` runs the same setup and
`schema::apply_continuity_migration`, and must write the same rows. Reference tooling only.
"""

from __future__ import annotations

import json
import sqlite3
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[3] / "src"))

from sylvia_gm.infrastructure.sqlite_continuity import apply_migration, read_view  # noqa: E402

SCHEMA = [
    "CREATE TABLE campaigns (campaign_id TEXT PRIMARY KEY, revision INTEGER NOT NULL)",
    "CREATE TABLE campaign_operations (operation_id TEXT PRIMARY KEY)",
    "CREATE TABLE campaign_revisions (campaign_id TEXT NOT NULL, revision INTEGER NOT NULL)",
    "CREATE TABLE campaign_plans (campaign_id TEXT NOT NULL, plan_revision INTEGER NOT NULL, "
    "acceptance_status TEXT NOT NULL, content_json TEXT NOT NULL, resulting_campaign_revision INTEGER NOT NULL)",
    "CREATE TABLE agent_sessions (session_id TEXT PRIMARY KEY, campaign_id TEXT, role TEXT NOT NULL)",
    "CREATE TABLE agent_session_messages (session_id TEXT NOT NULL, message_id TEXT NOT NULL, "
    "kind TEXT NOT NULL, content_json TEXT NOT NULL)",
]
PLAN = {"campaign_plan": {
    "starting_location": {"id": "small-town"},
    "initial_state": {"facts": [{"id": "weather", "fact": "Rain has closed the north road.", "known_by": ["player"]}]},
}}
EVIDENCE = [
    ("scene-1", {"kind": "campaign_scene", "act_id": "act-2", "location_id": "capital-hospital",
                 "summary": "Alrya is confined to the capital hospital.", "basis_message_ids": ["talk-1"]}),
    ("memory-1", {"kind": "campaign_memory", "fact_id": "alrya-location", "category": "location",
                  "text": "Alrya is confined to the capital hospital.", "visibility": "gm_private",
                  "known_by": ["alrya"], "basis_message_ids": ["talk-1"]}),
    ("reveal-1", {"kind": "campaign_secret_reveal", "secret_id": "rift-is-one-way", "audience": ["player", "alrya"],
                  "basis_message_ids": ["talk-2"]}),
]
SETUP: list[tuple[str, list[object]]] = [
    *((statement, []) for statement in SCHEMA),
    ("INSERT INTO campaigns VALUES ('campaign-legacy', 7)", []),
    ("INSERT INTO campaign_plans VALUES (?, ?, ?, ?, ?)", ["campaign-legacy", 1, "accepted", json.dumps(PLAN), 2]),
    ("INSERT INTO agent_sessions VALUES ('dm-legacy', 'campaign-legacy', 'dm')", []),
    *(("INSERT INTO agent_session_messages VALUES (?, ?, 'evidence', ?)", ["dm-legacy", message_id, json.dumps(content)])
      for message_id, content in EVIDENCE),
]


def main() -> None:
    connection = sqlite3.connect(":memory:", isolation_level=None)
    connection.row_factory = sqlite3.Row
    connection.execute("PRAGMA foreign_keys = ON")
    for statement, parameters in SETUP:
        connection.execute(statement, parameters)
    connection.execute("BEGIN IMMEDIATE")
    apply_migration(connection)
    tables = [name for (name,) in connection.execute(
        "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")]
    rows = {table: [list(row) for row in connection.execute(f'SELECT * FROM "{table}" ORDER BY rowid')]
            for table in tables}
    view = read_view(connection, "campaign-legacy")
    connection.rollback()
    connection.close()
    record = {
        "python": sys.version.split()[0],
        "setup": [{"sql": statement, "parameters": parameters} for statement, parameters in SETUP],
        "rows": rows,
        "view": {"current_scene": view.current_scene and dict(view.current_scene),
                 "fact_ids": sorted(fact["record_id"] for fact in view.facts),
                 "reveals": {key: list(value) for key, value in view.reveals.items()},
                 "record_count": len(view.records)},
    }
    (HERE / "continuity_migration.json").write_bytes(
        (json.dumps(record, indent=1, ensure_ascii=True, default=str) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
