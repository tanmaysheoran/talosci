use super::*;
use crate::index::TagInfo;

struct Push {
    site: Site,
    host: TalosRepo,
    first: Hash,
    tip: Hash,
    derivation: Hash,
    inventory: SyncInventory,
}

fn copy(source: &TalosRepo, host: &TalosRepo, inventory: &SyncInventory) {
    for (kind, ids) in [
        ("chunk", &inventory.chunks),
        ("layout", &inventory.layouts),
        ("object", &inventory.objects),
    ] {
        for id in ids {
            let raw = source.export_raw_blob(kind, id).unwrap();
            host.import_raw_blob(kind, id, &raw).unwrap();
        }
    }
}

fn uploaded() -> Push {
    let site = Site::with_history(&[("a.txt", b"one\n"), ("shared.bin", &noise(3, 60_000))]);
    let source = site.repo();
    let first = source.resolve_rev("HEAD").unwrap();
    site.stage(&[("a.txt", b"two\n")]);
    let staged = source.staged_entries().unwrap()["a.txt"].artifact_id;
    let derivation = source.record_derivation(&receipt(staged, staged)).unwrap();
    let left = source
        .commit(
            "left",
            Some("Tester"),
            ActorType::Human,
            vec![derivation],
            None,
            vec![],
        )
        .unwrap();
    let second_parent = Snapshot {
        parents: vec![first],
        message: "right".into(),
        ..source.get_snapshot(&first.to_hex()).unwrap().1
    };
    let right = source.objects.put(&second_parent).unwrap();
    let merge = Snapshot {
        parents: vec![left, right],
        message: "merge".into(),
        ..source.get_snapshot(&left.to_hex()).unwrap().1
    };
    let tip = source.objects.put(&merge).unwrap();
    let inventory = source.collect_sync_inventory(&tip.to_hex()).unwrap();
    fs::create_dir(site.base().join("host")).unwrap();
    let host = TalosRepo::init(site.base().join("host"), true).unwrap();
    copy(&source, &host, &inventory);
    Push {
        site,
        host,
        first,
        tip,
        derivation,
        inventory,
    }
}

impl Push {
    fn branch(&self) -> Result<HostedPublication> {
        self.host
            .publish_hosted_branch("topic", None, &self.tip, "Tester", false)
    }

    fn tag(&self) -> Result<HostedPublication> {
        self.host.publish_hosted_tag(&TagInfo {
            name: "v1".into(),
            target: self.tip,
            annotation: None,
        })
    }

    fn files(&self) -> Vec<(&'static str, PathBuf)> {
        let chunks = &self.inventory.chunks;
        let objects = &self.inventory.objects;
        chunks
            .iter()
            .map(|id| ("store/chunks", self.host.chunks.chunk_path(id)))
            .chain(
                objects
                    .iter()
                    .map(|id| ("store/objects", self.host.objects.object_path(id))),
            )
            .collect()
    }

    fn is_untouched(&self) -> bool {
        let index = &self.host.index;
        self.host.get_ref("refs/heads/topic").unwrap().is_none()
            && self.host.tag_list().unwrap().is_empty()
            && index.list_snapshot_ids().unwrap().is_empty()
            && rows(&self.host, "derivations").is_empty()
    }
}

#[test]
fn a_hosted_graph_is_durable_before_it_is_indexed() {
    for tag in [false, true] {
        let push = uploaded();
        assert!(push.is_untouched());
        let (result, records) = traced(&push.site.base(), || {
            if tag {
                push.tag()
            } else {
                push.branch()
            }
        });
        assert!(matches!(result, HostedPublication::Published));
        for (area, file) in push.files() {
            let root = push.host.common_dir.join(area);
            for used in [Event::DerivationIndexed, Event::SnapshotIndexed] {
                check_durable(&records, &root, &file, |record| record.event == used)
                    .unwrap_or_else(|error| panic!("{}: {error}", file.display()));
            }
        }
        let mut indexed = push.host.index.list_snapshot_ids().unwrap();
        indexed.sort();
        assert_eq!(indexed, push.inventory.snapshots);
        assert_eq!(indexed.len(), 4);
        let row: Derivation = push.host.objects.get(&push.derivation).unwrap();
        assert_eq!(
            push.host
                .index
                .lookup_derivation_by_key(&row.derivation_key)
                .unwrap(),
            Some(push.derivation)
        );
    }
}

#[test]
fn a_failed_confirmation_neither_indexes_nor_names_the_push() {
    let push = uploaded();
    let publish: [&dyn Fn() -> Result<HostedPublication>; 2] = [&|| push.branch(), &|| push.tag()];
    for attempt in publish {
        for (_, file) in push.files() {
            let target = file.clone();
            let (_, records) = failing(
                &push.site.base(),
                Event::ConfirmExisting,
                0,
                move |path| path == target,
                attempt,
            );
            for event in [Event::DerivationIndexed, Event::SnapshotIndexed] {
                assert!(!attempted(&records, event), "{}", file.display());
            }
            assert!(push.is_untouched());
        }
    }
    assert!(matches!(
        push.branch().unwrap(),
        HostedPublication::Published
    ));
    assert!(matches!(push.tag().unwrap(), HostedPublication::Published));
}

#[test]
fn damaged_history_is_neither_indexed_nor_named_until_it_is_repaired() {
    let push = uploaded();
    for (_, file) in push.files() {
        let original = fs::read(&file).unwrap();
        let mut damaged = original.clone();
        *damaged.last_mut().unwrap() ^= 1;
        for replacement in [None, Some(&damaged)] {
            fs::remove_file(&file).unwrap();
            if let Some(bytes) = replacement {
                fs::write(&file, bytes).unwrap();
            }
            assert!(push.branch().is_err(), "{}", file.display());
            assert!(push.tag().is_err(), "{}", file.display());
            assert!(push.is_untouched());
            fs::write(&file, &original).unwrap();
        }
    }
    assert!(matches!(
        push.branch().unwrap(),
        HostedPublication::Published
    ));
}

#[test]
fn a_stale_publication_is_rejected_before_the_graph_is_indexed() {
    let push = uploaded();
    let stale =
        push.host
            .publish_hosted_branch("topic", Some(&push.first), &push.tip, "Tester", false);
    assert!(matches!(stale.unwrap(), HostedPublication::Stale));
    assert!(push.is_untouched());
}

#[test]
fn a_preflight_lists_every_key_and_path_of_a_branching_history() {
    let push = uploaded();
    let plan = push.host.preflight_publication(&push.tip.to_hex()).unwrap();
    assert_eq!(plan.missing, None);
    assert_eq!(
        plan.paths,
        Some(BTreeSet::from(["a.txt".into(), "shared.bin".into()]))
    );
    let mut objects = BTreeSet::new();
    let mut chunks = BTreeSet::new();
    let mut layouts = BTreeSet::new();
    for id in &push.inventory.snapshots {
        let snapshot: Snapshot = push.host.objects.get(id).unwrap();
        let tree: Tree = push.host.objects.get(&snapshot.tree_id).unwrap();
        objects.extend([*id, snapshot.tree_id]);
        objects.extend(&snapshot.derivations);
        for entry in &tree.entries {
            let artifact = push.host.get_artifact(&entry.artifact_id).unwrap();
            let layout = push.host.load_layout(&artifact.content_hash).unwrap();
            objects.insert(entry.artifact_id);
            layouts.insert(artifact.content_hash);
            chunks.extend(layout.referenced_chunks());
        }
    }
    for inventory in [&plan.inventory, &push.inventory] {
        assert_eq!(inventory.snapshot_id, push.tip);
        assert_eq!(inventory.snapshots.len(), 4);
        assert!(inventory.objects.iter().eq(&objects));
        assert!(inventory.layouts.iter().eq(&layouts));
        assert!(inventory.chunks.iter().eq(&chunks));
        assert!(inventory.lazy_chunks.is_empty());
    }
    assert!(push.is_untouched());
}
