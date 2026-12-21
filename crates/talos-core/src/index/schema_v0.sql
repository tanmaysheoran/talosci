CREATE TABLE IF NOT EXISTS working_stat (
    path TEXT PRIMARY KEY,
    mtime_ns INTEGER NOT NULL,
    size_bytes INTEGER NOT NULL,
    artifact_id TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    hydrated INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS staging (
    path TEXT PRIMARY KEY,
    artifact_id TEXT,
    hydration TEXT NOT NULL,
    op TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS refs (
    name TEXT PRIMARY KEY,
    target_snapshot_id TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS snapshots (
    id TEXT PRIMARY KEY,
    tree_id TEXT NOT NULL,
    author TEXT NOT NULL,
    actor_type TEXT NOT NULL,
    message TEXT NOT NULL,
    timestamp TEXT NOT NULL,
    gate_status TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS snapshot_parents (
    snapshot_id TEXT NOT NULL,
    parent_id TEXT NOT NULL,
    ord INTEGER NOT NULL,
    PRIMARY KEY (snapshot_id, ord)
);

CREATE TABLE IF NOT EXISTS derivations (
    id TEXT PRIMARY KEY,
    derivation_key TEXT UNIQUE NOT NULL,
    stage TEXT NOT NULL,
    profile TEXT NOT NULL,
    solver_digest TEXT NOT NULL,
    metrics_json TEXT NOT NULL,
    compute_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS derivation_edges (
    derivation_id TEXT NOT NULL,
    direction TEXT NOT NULL,
    name TEXT NOT NULL,
    artifact_id TEXT NOT NULL,
    PRIMARY KEY (derivation_id, direction, name)
);
CREATE INDEX IF NOT EXISTS idx_derivation_edges_artifact
    ON derivation_edges(artifact_id, direction);

CREATE TABLE IF NOT EXISTS locks (
    path TEXT PRIMARY KEY,
    owner TEXT NOT NULL,
    branch TEXT NOT NULL,
    reason TEXT NOT NULL,
    acquired_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS layouts (
    content_hash TEXT PRIMARY KEY,
    encoding TEXT NOT NULL,
    layout_id TEXT NOT NULL,
    fallback_reason TEXT,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS conflicts (
    path TEXT PRIMARY KEY,
    base_artifact_id TEXT,
    ours_artifact_id TEXT,
    theirs_artifact_id TEXT,
    kind TEXT NOT NULL
);
