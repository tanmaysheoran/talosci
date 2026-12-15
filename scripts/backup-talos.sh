#!/usr/bin/env bash
# Atomic backup script for a hosted TalosCI data directory.
# Safely snapshots every SQLite database via SQLite's online `.backup` API before archiving CAS stores.
#
# Usage:
#   ./scripts/backup-talos.sh /srv/talos/data /srv/backups/talos
set -euo pipefail

DATA_DIR="${1:-${TALOS_DATA_DIR:-/data}}"
BACKUP_DIR="${2:-./backups}"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
STAGE="$(mktemp -d "${TMPDIR:-/tmp}/talos-backup-${STAMP}-XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT

mkdir -p "$BACKUP_DIR"

python3 - "$DATA_DIR" "$STAGE" <<'PY'
import shutil, sqlite3, sys
from pathlib import Path

src_root = Path(sys.argv[1]).resolve()
dst_root = Path(sys.argv[2]).resolve()

# 1. Online-safe SQLite backups for server.sqlite, workers.sqlite, and per-repo SQLite stores
for db_file in src_root.rglob("*.sqlite"):
    rel = db_file.relative_to(src_root)
    out = dst_root / rel
    out.parent.mkdir(parents=True, exist_ok=True)
    with sqlite3.connect(db_file) as src, sqlite3.connect(out) as dst:
        src.backup(dst)

# 2. Copy immutable CAS stores, configs, and project metadata (excluding transient work/cad-cache)
for item in src_root.rglob("*"):
    rel = item.relative_to(src_root)
    if any(part in {"work", "cad-cache", "workbench-merges"} for part in rel.parts):
        continue
    if item.suffix in {".sqlite", ".sqlite-wal", ".sqlite-shm"}:
        continue
    dest = dst_root / rel
    if item.is_dir():
        dest.mkdir(parents=True, exist_ok=True)
    elif item.is_file():
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(item, dest)
PY

ARCHIVE="${BACKUP_DIR}/talos-backup-${STAMP}.tar.gz"
tar -C "$STAGE" -czf "$ARCHIVE" .
echo "Created atomic TalosCI backup: ${ARCHIVE}"
