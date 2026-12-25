PRAGMA defer_foreign_keys = ON;
CREATE TEMP TABLE campaign_operations_repair_shadow AS SELECT * FROM campaign_operations;
CREATE TEMP TABLE campaign_lifecycle_transitions_repair_shadow AS SELECT * FROM campaign_lifecycle_transitions;
DROP TABLE campaign_lifecycle_transitions;
DROP TABLE campaign_operations;
CREATE TABLE campaign_operations (
    operation_id TEXT PRIMARY KEY,
    operation_kind TEXT NOT NULL,
    campaign_id TEXT NOT NULL,
    semantic_payload_json TEXT NOT NULL,
    semantic_payload_sha256 TEXT NOT NULL,
    result_json TEXT NOT NULL,
    basis_turn_id TEXT,
    basis_lock_id TEXT,
    basis_revision INTEGER NOT NULL CHECK (basis_revision >= 0),
    resulting_revision INTEGER NOT NULL CHECK (resulting_revision >= 0),
    FOREIGN KEY (campaign_id, basis_turn_id) REFERENCES turns(campaign_id, turn_id),
    FOREIGN KEY (basis_lock_id) REFERENCES campaign_locks(lock_id),
    CHECK (
        (basis_turn_id IS NULL AND basis_lock_id IS NULL
            AND operation_kind IN (
                'rename_campaign', 'archive_campaign', 'restore_campaign',
                'trash_campaign', 'purge_campaign', 'repair_campaign'
            ))
        OR
        (basis_turn_id IS NOT NULL AND basis_lock_id IS NOT NULL
            AND operation_kind != 'purge_campaign')
    )
);
CREATE TABLE campaign_lifecycle_transitions (
    operation_id TEXT PRIMARY KEY,
    campaign_id TEXT NOT NULL,
    operation_kind TEXT NOT NULL,
    basis_revision INTEGER NOT NULL,
    resulting_revision INTEGER NOT NULL,
    from_lifecycle TEXT NOT NULL,
    to_lifecycle TEXT NOT NULL,
    from_writer TEXT NOT NULL,
    to_writer TEXT NOT NULL,
    designated_session_id TEXT,
    FOREIGN KEY (operation_id) REFERENCES campaign_operations(operation_id),
    FOREIGN KEY (campaign_id) REFERENCES campaigns(campaign_id) ON DELETE CASCADE,
    FOREIGN KEY (designated_session_id) REFERENCES agent_sessions(session_id),
    UNIQUE (campaign_id, resulting_revision),
    CHECK (
        operation_kind IN (
            'rename_campaign', 'archive_campaign', 'restore_campaign', 'trash_campaign',
            'repair_campaign'
        )
    ),
    CHECK (resulting_revision = basis_revision + 1),
    CHECK (from_lifecycle IN ('active', 'archived', 'tombstoned')),
    CHECK (to_lifecycle IN ('active', 'archived', 'tombstoned')),
    CHECK (from_writer IN ('none', 'builder', 'dm')),
    CHECK (to_writer IN ('none', 'builder', 'dm'))
);
INSERT INTO campaign_operations SELECT * FROM campaign_operations_repair_shadow;
INSERT INTO campaign_lifecycle_transitions SELECT * FROM campaign_lifecycle_transitions_repair_shadow;
DROP TABLE campaign_lifecycle_transitions_repair_shadow;
DROP TABLE campaign_operations_repair_shadow;
