use super::*;
use crate::cas::durability::trace::{Action, Trace};
use crate::cas::durability::Event;
use crate::{cas::Hash, objects::LockRecord};

#[test]
fn sqlite_index_layouts_refs_locks_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let idx = SqliteIndex::open(&dir.path().join("index.sqlite")).unwrap();

    let ch = Hash::of_bytes(b"wing.stl");
    let lid = Hash::of_bytes(b"layout");
    idx.upsert_layout(&ch, "mesh-cells-v1", &lid, None).unwrap();
    let got = idx.get_layout(&ch).unwrap().unwrap();
    assert_eq!(got.encoding, "mesh-cells-v1");
    assert_eq!(got.layout_id, lid);

    let snap = Hash::of_bytes(b"snap1");
    idx.set_ref("refs/heads/main", &snap).unwrap();
    assert_eq!(idx.get_ref("refs/heads/main").unwrap(), Some(snap));

    idx.upsert_lock(&LockRecord {
        path: "cad/front_wing.step".to_string(),
        owner: "tanmay".to_string(),
        branch: "main".to_string(),
        reason: "adjust endplate".to_string(),
        acquired_at: "2026-12-14T00:00:00Z".to_string(),
    })
    .unwrap();
    assert_eq!(idx.list_locks().unwrap().len(), 1);
}

#[test]
fn migrate_v2_staging_with_restorable_backup() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("index.sqlite");
    let previous = Connection::open(&path).unwrap();
    previous
        .execute_batch(include_str!("schema_v0.sql"))
        .unwrap();
    previous
        .execute_batch(include_str!("schema_v1.sql"))
        .unwrap();
    previous
        .execute_batch(include_str!("schema_v2.sql"))
        .unwrap();
    previous.pragma_update(None, "user_version", 2).unwrap();
    let artifact = Hash::of_bytes(b"existing stage");
    previous
        .execute(
            "INSERT INTO staging VALUES ('solver.sh', ?1, 'eager', 'add')",
            [artifact.to_hex()],
        )
        .unwrap();
    drop(previous);

    let current = SqliteIndex::open(&path).unwrap();
    let staged = current.list_staging().unwrap();
    assert_eq!(staged[0].artifact_id, Some(artifact));
    assert_eq!(staged[0].mode, "0644");
    let restored_path = directory.path().join("restored.sqlite");
    std::fs::copy(
        directory.path().join("index.sqlite.pre-v3.bak"),
        &restored_path,
    )
    .unwrap();
    let backup = Connection::open(&restored_path).unwrap();
    let version: i64 = backup
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 2);
    assert!(backup.prepare("SELECT mode FROM staging").is_err());
    drop(backup);
    assert_eq!(
        SqliteIndex::open(&restored_path)
            .unwrap()
            .list_staging()
            .unwrap(),
        staged
    );
}

#[test]
fn migrate_wal_index_with_restorable_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("index.sqlite");
    let legacy = Connection::open(&path).unwrap();
    legacy.pragma_update(None, "journal_mode", "WAL").unwrap();
    legacy.execute_batch(include_str!("schema_v0.sql")).unwrap();
    let snapshot = Hash::of_bytes(b"legacy snapshot");
    legacy
        .execute(
            "INSERT INTO refs VALUES ('refs/heads/main', ?1, '2025-01-01T00:00:00Z')",
            [snapshot.to_hex()],
        )
        .unwrap();
    std::fs::write(dir.path().join("HEAD"), "ref: refs/heads/main\n").unwrap();
    assert!(dir.path().join("index.sqlite-wal").exists());

    let index = SqliteIndex::open(&path).unwrap();
    let history = index.list_reflog(None).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].reference, "HEAD");
    assert_eq!(history[1].reference, "refs/heads/main");
    for entry in history {
        assert_eq!(entry.old_snapshot, None);
        assert_eq!(entry.new_snapshot, Some(snapshot));
        assert_eq!(entry.operation, "initialize");
    }
    assert!(index.pending_ref_audit().unwrap().is_empty());
    assert_eq!(index.retained_snapshots(0).unwrap(), vec![snapshot]);
    assert_eq!(index.get_ref("refs/heads/main").unwrap(), Some(snapshot));

    let backup = dir.path().join("index.sqlite.pre-v1.bak");
    let restored_path = dir.path().join("restored.sqlite");
    std::fs::copy(backup, &restored_path).unwrap();
    let restored = Connection::open(&restored_path).unwrap();
    let version: i64 = restored
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 0);
    let target: String = restored
        .query_row("SELECT target_snapshot_id FROM refs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(snapshot.to_hex(), target);
    assert!(restored.prepare("SELECT * FROM reflog").is_err());
    assert_eq!(
        SqliteIndex::open(&restored_path)
            .unwrap()
            .get_ref("refs/heads/main")
            .unwrap(),
        Some(snapshot)
    );
}

#[test]
fn ref_and_recovery_rows_rollback_together() {
    let dir = tempfile::tempdir().unwrap();
    let index = SqliteIndex::open(&dir.path().join("index.sqlite")).unwrap();
    let first = Hash::of_bytes(b"first");
    let second = Hash::of_bytes(b"second");
    let reference = "refs/heads/main";
    index.set_ref(reference, &first).unwrap();
    index
        .connection()
        .execute_batch(
            "CREATE TRIGGER reject_outbox BEFORE INSERT ON pending_audit_events
         BEGIN SELECT RAISE(ABORT, 'interrupt outbox'); END;",
        )
        .unwrap();
    assert!(index
        .compare_and_swap_ref(reference, Some(&first), &second)
        .is_err());
    assert_eq!(index.get_ref(reference).unwrap(), Some(first));
    assert_eq!(index.list_reflog(None).unwrap().len(), 1);
    assert_eq!(index.pending_ref_audit().unwrap().len(), 1);
    assert_eq!(index.retained_snapshots(0).unwrap(), vec![first]);
    index
        .connection()
        .execute_batch("DROP TRIGGER reject_outbox; BEGIN IMMEDIATE")
        .unwrap();
    assert!(index
        .compare_and_swap_ref(reference, Some(&first), &second)
        .unwrap());
    index.connection().execute_batch("ROLLBACK").unwrap();
    assert_eq!(index.get_ref(reference).unwrap(), Some(first));
    assert_eq!(index.list_reflog(None).unwrap().len(), 1);
    assert!(!index
        .compare_and_swap_ref(reference, Some(&second), &first)
        .unwrap());
    assert_eq!(index.list_reflog(None).unwrap().len(), 1);
}

#[test]
fn unsupported_or_incomplete_legacy_index_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("index.sqlite");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE refs (name TEXT); PRAGMA user_version = 99")
        .unwrap();
    assert!(SqliteIndex::open(&path).is_err());
    assert_eq!(
        conn.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        99
    );
    conn.pragma_update(None, "user_version", 0).unwrap();
    assert!(SqliteIndex::open(&path).is_err());
    assert_eq!(
        conn.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert!(!dir.path().join("index.sqlite.pre-v1.bak").exists());
}

#[test]
fn migrate_v3_to_v4_backs_up_advances_version_and_isolates_workspace_copies() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("index.sqlite");
    let prev = Connection::open(&path).unwrap();
    prev.execute_batch(include_str!("schema_v0.sql")).unwrap();
    prev.execute_batch(include_str!("schema_v1.sql")).unwrap();
    prev.execute_batch(include_str!("schema_v2.sql")).unwrap();
    prev.execute_batch(include_str!("schema_v3.sql")).unwrap();
    prev.pragma_update(None, "user_version", 3).unwrap();
    let version = |conn: &Connection| -> i64 {
        conn.pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap()
    };

    let trace = Trace::install(dir.path());
    trace.once(Event::SyncDirectory, Action::Fail(5), |_| true);
    let error = SqliteIndex::open(&path).err().expect("backup is unsynced");
    assert!(error.storage_failure().is_some());
    assert_eq!(version(&prev), 3);
    drop((trace, prev));

    let idx = SqliteIndex::open(&path).unwrap();
    assert_eq!(version(idx.connection()), 4);
    assert!(dir.path().join("index.sqlite.pre-v4.bak").exists());

    let op = MeshOperationRow {
        workspace_id: 0,
        operation_id: "op-1".into(),
        active: true,
        kind: "merge".into(),
        phase: "needs_review".into(),
        operation_generation: 1,
        actor: "engineer".into(),
        target_ref: Some("refs/heads/main".into()),
        expected_target: Some(Hash::of_bytes(b"target")),
        source_ref: Some("refs/heads/feat".into()),
        expected_source: Some(Hash::of_bytes(b"source")),
        base_snapshot: Some(Hash::of_bytes(b"base")),
        ours_snapshot: Some(Hash::of_bytes(b"target")),
        theirs_snapshot: Some(Hash::of_bytes(b"source")),
        base_evidence_json: "{}".into(),
        pre_state_digest: Hash::of_bytes(b"pre"),
        enclosing_cursor: None,
        policy_digest: Hash::of_bytes(b"policy"),
        metadata_json: "{}".into(),
        created_at: "2026-12-23T00:00:00Z".into(),
        updated_at: "2026-12-23T00:00:00Z".into(),
    };
    idx.upsert_mesh_operation(&op).unwrap();
    assert!(idx.active_mesh_operation().unwrap().is_some());

    let scratch_path = dir.path().join("scratch.sqlite");
    idx.backup_for_workspace(&scratch_path).unwrap();
    let scratch = SqliteIndex::open(&scratch_path).unwrap();
    assert!(scratch.active_mesh_operation().unwrap().is_none());
}
