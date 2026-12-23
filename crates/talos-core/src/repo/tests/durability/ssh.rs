use super::remotes::*;
use super::*;
use crate::remote::{chunk_key, object_key, serve_ssh};

fn request(header: serde_json::Value, payload: &[u8]) -> Vec<u8> {
    let mut input = serde_json::to_vec(&header).unwrap();
    input.push(b'\n');
    input.extend_from_slice(payload);
    input
}

#[test]
fn t13_t14_ssh_publication_reestablishes_the_whole_graph() {
    let site = site();
    let root = site.base().join("ssh");
    LocalFsRemote::open_or_create(&root).unwrap();
    let repo = site.repo();
    let tip = head(&site);
    let inventory = repo.collect_sync_inventory("HEAD").unwrap();
    let put = |key: String, bytes: &[u8]| {
        serve_ssh(
            &root,
            &request(serde_json::json!({"op": "put", "key": key}), bytes),
        )
    };
    let chunk = inventory.chunks[0];
    let framed = repo.export_raw_blob("chunk", &chunk).unwrap();
    let wrong = chunk_key(&Hash::of_bytes(b"another chunk"));
    assert!(put(wrong.clone(), &framed).is_err());
    assert!(!root.join(wrong).exists());

    let (error, _) = failing(
        &site.base(),
        Event::SyncDirectory,
        0,
        |path| {
            within(path, "ssh/chunks") && fs::read_dir(path).is_ok_and(|mut d| d.next().is_some())
        },
        || put(chunk_key(&chunk), &framed),
    );
    assert!(error.storage_failure().unwrap().installed());
    for (kind, ids) in [
        ("chunk", &inventory.chunks),
        ("layout", &inventory.layouts),
        ("object", &inventory.objects),
    ] {
        for id in ids {
            let key = format!("{kind}s/{}/{id}", &id.to_hex()[..2]);
            put(key, &repo.export_raw_blob(kind, id).unwrap()).unwrap();
        }
    }

    let publish = || {
        let header = serde_json::json!({
            "op": "publish", "name": REF, "expected": null, "target": tip, "actor": null
        });
        serve_ssh(&root, &request(header, &[]))
    };
    let store = LocalFsRemote::open_or_create(&root).unwrap();
    for (event, directory) in [
        (Event::ConfirmExisting, "ssh/chunks"),
        (Event::ConfirmExisting, "ssh/objects"),
        (Event::SyncDirectory, "ssh/objects"),
    ] {
        let (_, records) = failing(
            &site.base(),
            event,
            0,
            |path| within(path, directory),
            publish,
        );
        assert!(!attempted(&records, Event::RefPublished));
        assert_eq!(store.get_ref(REF).unwrap(), None);
    }
    let chunk_path = root.join(chunk_key(&chunk));
    fs::write(&chunk_path, b"not a chunk frame").unwrap();
    assert!(publish().is_err());
    assert_eq!(store.get_ref(REF).unwrap(), None);
    fs::write(chunk_path, framed).unwrap();
    let (_, records) = traced(&site.base(), publish);
    for id in &inventory.objects {
        check_durable(&records, &root, &root.join(object_key(id)), |record| {
            record.event == Event::RefPublished
        })
        .unwrap();
    }
    assert_eq!(store.get_ref(REF).unwrap(), Some(tip));
}
