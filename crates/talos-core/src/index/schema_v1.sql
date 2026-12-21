CREATE TABLE reflog (
    id INTEGER PRIMARY KEY,
    reference TEXT NOT NULL,
    old_snapshot TEXT,
    new_snapshot TEXT,
    actor TEXT NOT NULL,
    timestamp TEXT NOT NULL,
    operation TEXT NOT NULL,
    reason TEXT NOT NULL,
    CHECK (old_snapshot IS NOT NULL OR new_snapshot IS NOT NULL)
);
CREATE INDEX reflog_reference_id ON reflog(reference, id DESC);

CREATE TABLE pending_audit_events (
    id TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
    reflog_id INTEGER NOT NULL UNIQUE REFERENCES reflog(id)
);

CREATE TABLE gc_retention (
    snapshot_id TEXT PRIMARY KEY,
    changed_at INTEGER NOT NULL
);
CREATE INDEX gc_retention_changed_at ON gc_retention(changed_at);

CREATE TABLE gc_pins (
    owner TEXT NOT NULL,
    object_kind TEXT NOT NULL CHECK (object_kind IN ('snapshot', 'artifact', 'derivation', 'chunk', 'workspace')),
    object_id TEXT NOT NULL,
    PRIMARY KEY (owner, object_kind, object_id)
);

CREATE TABLE tag_metadata (
    ref_name TEXT PRIMARY KEY REFERENCES refs(name) ON DELETE CASCADE,
    creator TEXT NOT NULL,
    created_at TEXT NOT NULL,
    message TEXT NOT NULL
);

CREATE TABLE branch_upstreams (
    ref_name TEXT PRIMARY KEY REFERENCES refs(name) ON UPDATE CASCADE ON DELETE CASCADE,
    remote TEXT NOT NULL,
    branch TEXT NOT NULL
);

CREATE TABLE stashes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    base TEXT NOT NULL,
    staged TEXT NOT NULL,
    workspace TEXT NOT NULL,
    message TEXT NOT NULL,
    created_at TEXT NOT NULL,
    dropped_at TEXT
);
