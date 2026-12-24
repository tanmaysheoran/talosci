use std::sync::Arc;

use super::operations::*;
use super::*;

type Operation = fn(&Guest, &Site, &TalosRepo) -> Result<Value>;

enum Cut {
    At(Event, fn(&Path) -> bool),
    LastChunk,
    Stored(&'static str),
    Returned,
    Completed,
}

use Cut::{At, Completed, Returned, Stored};

pub(super) struct Scenario {
    pub(super) site: &'static str,
    pub(super) repository: &'static str,
    pub(super) checkpoint: &'static str,
    cut: Cut,
    pub(super) run: Operation,
}

fn chunk(path: &Path) -> bool {
    within(path, "work/.talos/store/chunks") && path.extension().is_some()
}

fn chunk_leaf(path: &Path) -> bool {
    let store = "work/.talos/store/chunks/";
    path.to_string_lossy()
        .split_once(store)
        .is_some_and(|(_, shard)| shard.len() == 5)
}

fn object_of(path: &Path, kind: &str) -> bool {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|value| value["type"] == kind)
}

fn local(checkpoint: &'static str, cut: Cut, run: Operation) -> Scenario {
    Scenario {
        site: "local",
        repository: "work",
        checkpoint,
        cut,
        run,
    }
}

fn from(site: &'static str, checkpoint: &'static str, cut: Cut, run: Operation) -> Scenario {
    Scenario {
        site,
        ..local(checkpoint, cut, run)
    }
}

pub(super) fn scenario(case: &str) -> Scenario {
    let remote_ref: fn(&Path) -> bool = |path| path.ends_with(REMOTE_REF);
    match case {
        "C01" => local(
            "shard_created",
            At(Event::CreateDirectory, chunk_leaf),
            add_fresh,
        ),
        "C02" => local("chunk_file_synced", At(Event::SyncFile, chunk), add_fresh),
        "C03" => local(
            "chunk_installed_new_shard",
            At(Event::Install, chunk),
            add_fresh,
        ),
        "C04" => local(
            "chunk_installed_old_shard",
            At(Event::Install, chunk),
            add_sibling,
        ),
        "C05" => local(
            "leaf_synced",
            At(Event::SyncDirectory, installed_leaf),
            add_fresh,
        ),
        "C06" => local("chunk_put_returned", Returned, put_chunk),
        "C07" => local("layout_installed", Stored("layout"), add_fresh),
        "C08" => local("replacement_returned", Returned, replace_layout),
        "C09" => local("add_returned", Returned, add_fresh),
        "C10" => from("staged", "tree_installed", Stored("tree"), commit_staged),
        "C11" => from(
            "staged",
            "snapshot_installed",
            Stored("snapshot"),
            commit_staged,
        ),
        "C12" => from(
            "staged",
            "workspace_marked",
            At(Event::WorkspaceMarked, |_| true),
            commit_with_workspace_change,
        ),
        "C13" => from(
            "staged",
            "sqlite_commit_returned",
            At(Event::WorkspaceCommitted, |_| true),
            commit_staged,
        ),
        "C14" => from("staged", "commit_returned", Returned, commit_staged),
        "C15" => local("adoption_returned", Returned, adopt_after_failure),
        "C16" => from(
            "ahead",
            "remote_blob_installed",
            At(Event::Install, |path| within(path, "remote/chunks")),
            push,
        ),
        "C17" => from(
            "rewritten",
            "displaced_recorded",
            At(Event::WriteTemp, remote_ref),
            push_leased,
        ),
        "C18" => from(
            "ahead",
            "remote_ref_renamed",
            At(Event::Install, remote_ref),
            push,
        ),
        "C19" => from("rewritten", "push_returned", Returned, push_leased),
        "C20" => from("ahead", "tag_put_returned", Returned, push_tag),
        "C21" => from("ahead", "ssh_publish_returned", Returned, publish_over_ssh),
        "C22" => Scenario {
            repository: "receiver",
            ..local("fetch_returned", Returned, fetch)
        },
        "C23" => local(
            "source_publication_returned",
            Returned,
            publish_from_scratch,
        ),
        "C24" => Scenario {
            repository: "partial",
            ..local("hydration_returned", Returned, hydrate)
        },
        "C25" => local(
            "page_file_synced",
            At(Event::SyncFile, chunk),
            transfers::install,
        ),
        "C26" => local(
            "page_first_install",
            At(Event::Install, chunk),
            transfers::install,
        ),
        "C27" => local("page_last_install", Cut::LastChunk, transfers::install),
        "C28" => local(
            "page_before_directory_sync",
            At(Event::GroupInstalled, |_| true),
            transfers::install,
        ),
        "C29" => local(
            "page_root_synced",
            At(Event::GroupConfirmed, |_| true),
            transfers::install,
        ),
        "C30" => local("page_returned", Returned, transfers::install),
        "C31" => local(
            "page_before_index",
            At(Event::ObjectStored, |_| true),
            transfers::publish,
        ),
        "C32" => local(
            "page_indexed",
            At(Event::LayoutSelected, |_| true),
            transfers::publish,
        ),
        "C33" => local("page_publication_returned", Returned, transfers::publish),
        "C34" => Scenario {
            repository: "receiver",
            ..local("acquisition_returned", Returned, transfers::acquire)
        },
        "control-complete" => from("staged", "control_complete", Completed, commit_staged),
        "control-missing-event" => from(
            "staged",
            "never",
            At(Event::RefPublished, |_| true),
            commit_staged,
        ),
        _ => panic!("unknown crash case '{case}'"),
    }
}

pub(super) fn installed_leaf(path: &Path) -> bool {
    chunk_leaf(path)
        && fs::read_dir(path).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|entry| entry.path().extension().is_some_and(|kind| kind == "chk"))
        })
}

fn latest_install(records: &[Record]) -> Option<&Path> {
    records
        .iter()
        .rev()
        .find(|record| record.event == Event::Install && record.outcome == Outcome::Succeeded)
        .map(|record| record.path.as_path())
}

fn candidate(records: &[Record]) -> Option<Value> {
    records
        .iter()
        .rev()
        .filter(|record| record.event == Event::Install && record.outcome == Outcome::Succeeded)
        .find_map(|record| {
            let bytes = fs::read(&record.path).ok()?;
            let snapshot: Snapshot = serde_json::from_slice(&bytes).ok()?;
            (snapshot.obj_type == "snapshot").then(|| {
                json!({
                    "candidate": Hash::of_bytes(&bytes), "parents": snapshot.parents,
                    "tree": snapshot.tree_id
                })
            })
        })
}

fn stop_here(guest: &Guest, checkpoint: &str, records: &[Record], output: Value) -> ! {
    let trail: Vec<String> = records
        .iter()
        .map(|record| {
            let path = record
                .path
                .strip_prefix(&guest.data)
                .unwrap_or(&record.path);
            format!("{:?} {:?} {}", record.event, record.outcome, path.display())
        })
        .collect();
    guest.emit(
        "checkpoint",
        json!({
            "checkpoint": checkpoint, "output": output, "candidate": candidate(records),
            "sequence": trail.len(), "trail": trail[trail.len().saturating_sub(12)..],
            "workspace_committed": completed(records, Event::WorkspaceCommitted)
        }),
    );
    loop {
        std::thread::park();
    }
}

pub(super) fn exercise(guest: &Arc<Guest>) {
    let scenario = scenario(&guest.case);
    let site = guest.site(scenario.site);
    let repo = TalosRepo::open(site.base().join(scenario.repository)).unwrap();
    guest.emit(
        "start",
        json!({
            "site": scenario.site, "repository": scenario.repository, "state": describe(&repo)
        }),
    );
    let trace = Trace::install(&site.base());
    let observe = Arc::new(trace.observer());
    let stop = {
        let (guest, observe) = (guest.clone(), observe.clone());
        move || stop_here(&guest, scenario.checkpoint, &observe(), Value::Null)
    };
    match scenario.cut {
        At(event, matches) => trace.once(event, Action::After(Arc::new(stop)), matches),
        Cut::LastChunk => {
            let count = transfers::members(guest);
            trace.nth(
                Event::Install,
                count - 1,
                Action::After(Arc::new(stop)),
                chunk,
            );
        }
        Stored(kind) => {
            let observe = observe.clone();
            let stop_at_kind = move || {
                if latest_install(&observe()).is_some_and(|path| object_of(path, kind)) {
                    stop();
                }
            };
            let objects = |path: &Path| within(path, "work/.talos/store/objects");
            trace.always(
                Event::Install,
                Action::After(Arc::new(stop_at_kind)),
                objects,
            );
        }
        Returned | Completed => {}
    }
    let output = (scenario.run)(guest, &site, &repo).unwrap();
    if matches!(scenario.cut, Returned) {
        stop_here(guest, scenario.checkpoint, &observe(), output);
    }
    guest.emit("completed", json!({"output": output}));
}
