use std::sync::Mutex;

use super::*;
use crate::remote::{fetch_from_backend, push_to_backend, RemoteBackend};

const REF: &str = "refs/heads/main";

type KeyMatch = fn(&str) -> bool;

#[derive(Default)]
struct ObjectService {
    blobs: Mutex<BTreeMap<String, Vec<u8>>>,
    refs: Mutex<BTreeMap<String, Hash>>,
    puts: Mutex<Vec<String>>,
    failing: Mutex<Option<KeyMatch>>,
}

impl RemoteBackend for ObjectService {
    fn exists(&self, key: &str) -> Result<bool> {
        Ok(self.blobs.lock().unwrap().contains_key(key))
    }

    fn get(&self, key: &str) -> Result<Vec<u8>> {
        let blobs = self.blobs.lock().unwrap();
        blobs
            .get(key)
            .cloned()
            .ok_or_else(|| TalosError::InvalidOperation(format!("no such key: {key}")))
    }

    fn put(&self, key: &str, data: &[u8]) -> Result<()> {
        self.puts.lock().unwrap().push(key.into());
        self.blobs.lock().unwrap().insert(key.into(), data.into());
        match *self.failing.lock().unwrap() {
            Some(fails) if fails(key) => Err(TalosError::InvalidOperation(
                "service lost the request".into(),
            )),
            _ => Ok(()),
        }
    }

    fn list_refs(&self) -> Result<BTreeMap<String, Hash>> {
        Ok(self.refs.lock().unwrap().clone())
    }

    fn get_ref(&self, name: &str) -> Result<Option<Hash>> {
        Ok(self.refs.lock().unwrap().get(name).copied())
    }

    fn supports_conditional_refs(&self) -> bool {
        true
    }

    fn compare_and_swap_ref(
        &self,
        name: &str,
        expected: Option<&Hash>,
        target: &Hash,
        _: Option<&str>,
    ) -> Result<()> {
        let mut refs = self.refs.lock().unwrap();
        if refs.get(name) != expected {
            return Err(TalosError::InvalidOperation("ref changed".into()));
        }
        refs.insert(name.into(), *target);
        Ok(())
    }
}

#[test]
fn t20_custom_adapters_keep_their_own_storage_contract() {
    let site = Site::with_history(&[("a.txt", b"one\n"), ("data.bin", &noise(1, 90_000))]);
    let service = ObjectService::default();
    for prefix in ["chunks/", "layouts/", "objects/"] {
        let service = ObjectService::default();
        *service.failing.lock().unwrap() = Some(match prefix {
            "chunks/" => |key| key.starts_with("chunks/"),
            "layouts/" => |key| key.starts_with("layouts/"),
            _ => |key| key.starts_with("objects/"),
        });
        let error = push_to_backend(&site.repo(), &service, "service", "main").unwrap_err();
        assert!(error.to_string().contains("lost the request"), "{error}");
        assert_eq!(service.get_ref(REF).unwrap(), None);
        *service.failing.lock().unwrap() = None;
        push_to_backend(&site.repo(), &service, "service", "main").unwrap();
        assert_eq!(
            service.get_ref(REF).unwrap(),
            Some(site.repo().resolve_rev("HEAD").unwrap())
        );
    }

    let ((), records) = traced(&site.base(), || {
        push_to_backend(&site.repo(), &service, "service", "main").map(drop)
    });
    assert!(records
        .iter()
        .all(|record| !within(&record.path, "remote") && !within(&record.path, "store")));
    let uploaded = std::mem::take(&mut *service.puts.lock().unwrap());
    assert_eq!(uploaded.len(), service.blobs.lock().unwrap().len());
    push_to_backend(&site.repo(), &service, "service", "main").unwrap();
    assert!(service.puts.lock().unwrap().is_empty());

    let receiver = Site::new();
    let report = fetch_from_backend(&receiver.repo(), &service, "service", "main", false).unwrap();
    assert_eq!(
        receiver
            .repo()
            .read_snapshot_file(&report.snapshot_id.to_hex(), "data.bin")
            .unwrap(),
        noise(1, 90_000)
    );
}

#[test]
fn t20_local_work_never_contacts_a_configured_remote() {
    let site = Site::with_history(&[("a.txt", b"one\n")]);
    let mut repo = site.repo();
    repo.remote_add("origin", "https://remote.invalid/team/project", None, None)
        .unwrap();
    drop(repo);
    let first = site.repo().resolve_rev("HEAD").unwrap();
    site.commit(&[("a.txt", b"two\n"), ("b.bin", &noise(3, 40_000))], "two");
    let repo = site.repo();
    repo.tag_create("release", None, None).unwrap();
    repo.checkout(&first.to_hex(), false, false).unwrap();
    assert_eq!(fs::read(site.work().join("a.txt")).unwrap(), b"one\n");
    repo.gc_with_options(false, true, true, &[]).unwrap();
    assert_explained(&site.recovered());
}
