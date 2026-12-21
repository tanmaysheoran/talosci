CREATE TABLE IF NOT EXISTS workspace_commit (id INTEGER PRIMARY KEY);
CREATE TABLE operations (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    kind TEXT NOT NULL,
    state TEXT NOT NULL
);
CREATE TABLE operation_steps (
    position INTEGER PRIMARY KEY,
    instruction TEXT NOT NULL
);
CREATE TABLE rewrite_map (
    original TEXT NOT NULL,
    replacement TEXT NOT NULL,
    actor TEXT NOT NULL,
    operation TEXT NOT NULL,
    validation_required INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (original, replacement)
);
