CREATE TABLE mesh_operations (
    workspace_id INTEGER NOT NULL,
    operation_id TEXT NOT NULL,
    active INTEGER NOT NULL DEFAULT 1,
    kind TEXT NOT NULL,
    phase TEXT NOT NULL,
    operation_generation INTEGER NOT NULL,
    actor TEXT NOT NULL,
    target_ref TEXT,
    expected_target TEXT,
    source_ref TEXT,
    expected_source TEXT,
    base_snapshot TEXT,
    ours_snapshot TEXT,
    theirs_snapshot TEXT,
    base_evidence_json TEXT NOT NULL,
    pre_state_digest TEXT NOT NULL,
    enclosing_cursor TEXT,
    policy_digest TEXT NOT NULL,
    metadata_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (workspace_id, operation_id)
);
CREATE UNIQUE INDEX idx_mesh_operations_active
    ON mesh_operations(workspace_id) WHERE active = 1;

CREATE TABLE mesh_groups (
    workspace_id INTEGER NOT NULL,
    operation_id TEXT NOT NULL,
    group_key TEXT NOT NULL,
    comparison_generation INTEGER NOT NULL,
    base_digest TEXT,
    ours_digest TEXT,
    theirs_digest TEXT,
    origin TEXT NOT NULL,
    ours_change TEXT NOT NULL,
    theirs_change TEXT NOT NULL,
    identity_kind TEXT NOT NULL,
    outcome TEXT NOT NULL,
    reason_codes_json TEXT NOT NULL,
    active_draft_id TEXT,
    active_candidate_id TEXT,
    counts_json TEXT NOT NULL,
    region_count INTEGER NOT NULL,
    dependencies_json TEXT NOT NULL,
    group_json TEXT NOT NULL,
    PRIMARY KEY (workspace_id, operation_id, group_key),
    FOREIGN KEY (workspace_id, operation_id)
        REFERENCES mesh_operations(workspace_id, operation_id) ON DELETE CASCADE
);

CREATE TABLE mesh_candidates (
    workspace_id INTEGER NOT NULL,
    operation_id TEXT NOT NULL,
    candidate_id TEXT NOT NULL,
    group_key TEXT NOT NULL,
    comparison_generation INTEGER NOT NULL,
    is_draft INTEGER NOT NULL,
    format_version INTEGER NOT NULL,
    descriptor_json TEXT NOT NULL,
    validation_digest TEXT,
    parent_draft_id TEXT,
    creation_generation INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (workspace_id, operation_id, candidate_id),
    FOREIGN KEY (workspace_id, operation_id)
        REFERENCES mesh_operations(workspace_id, operation_id) ON DELETE CASCADE
);

CREATE TABLE mesh_decisions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace_id INTEGER NOT NULL,
    operation_id TEXT NOT NULL,
    group_key TEXT NOT NULL,
    operation_generation INTEGER NOT NULL,
    comparison_generation INTEGER NOT NULL,
    region_id TEXT,
    action TEXT NOT NULL,
    candidate_or_draft_id TEXT,
    request_id TEXT,
    actor TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    FOREIGN KEY (workspace_id, operation_id)
        REFERENCES mesh_operations(workspace_id, operation_id) ON DELETE CASCADE
);
CREATE INDEX idx_mesh_decisions_op
    ON mesh_decisions(workspace_id, operation_id, group_key, id);
CREATE UNIQUE INDEX idx_mesh_decisions_request
    ON mesh_decisions(workspace_id, operation_id, request_id)
    WHERE request_id IS NOT NULL;

CREATE TABLE mesh_roots (
    workspace_id INTEGER NOT NULL,
    operation_id TEXT NOT NULL,
    root_kind TEXT NOT NULL,
    object_id TEXT NOT NULL,
    PRIMARY KEY (workspace_id, operation_id, root_kind, object_id),
    FOREIGN KEY (workspace_id, operation_id)
        REFERENCES mesh_operations(workspace_id, operation_id) ON DELETE CASCADE
);

CREATE TABLE derivation_receipts (
    derivation_id TEXT PRIMARY KEY,
    derivation_key TEXT NOT NULL,
    stage TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_derivation_receipts_key ON derivation_receipts(derivation_key);
INSERT OR IGNORE INTO derivation_receipts (derivation_id, derivation_key, stage, created_at)
    SELECT id, derivation_key, stage, created_at FROM derivations;
