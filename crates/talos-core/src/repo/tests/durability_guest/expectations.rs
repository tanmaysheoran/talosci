use super::*;
use crate::remote::{download_revision, LocalFsRemote};

pub(super) struct Fixtures(BTreeMap<String, Vec<u8>>);

#[derive(Default)]
pub(super) struct Verified {
    pub(super) files: usize,
    pub(super) bytes: usize,
}

impl Fixtures {
    pub(super) fn load(guest: &Guest, expected: &Value) -> Self {
        let generated = expected["generated"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let known = fs::read_dir(&guest.fixtures)
            .unwrap()
            .map(|entry| fs::read(entry.unwrap().path()).unwrap())
            .chain(
                generated
                    .iter()
                    .map(|text| text.as_str().unwrap().as_bytes().to_vec()),
            );
        Self(
            known
                .map(|bytes| (Hash::of_bytes(&bytes).to_hex(), bytes))
                .collect(),
        )
    }

    pub(super) fn history(&self, repo: &TalosRepo, verified: &mut Verified) {
        for (id, snapshot) in describe(repo)["snapshots"].as_object().unwrap() {
            for (path, fields) in snapshot["files"].as_object().unwrap() {
                let content = fields[1].as_str().unwrap();
                let known = &self.0[content];
                assert_eq!(fields[2], known.len());
                assert_eq!(&repo.read_snapshot_file(id, path).unwrap(), known, "{path}");
                verified.files += 1;
                verified.bytes += known.len();
            }
            for derivation in snapshot["derivations"].as_array().unwrap() {
                let id = Hash::from_hex(derivation.as_str().unwrap()).unwrap();
                let record: Derivation = repo.objects.get(&id).unwrap();
                for artifact in record.inputs.values().chain(record.outputs.values()) {
                    let content = repo.get_artifact(artifact).unwrap().content_hash.to_hex();
                    let bytes = repo.read_artifact_bytes(artifact).unwrap();
                    assert_eq!(bytes, self.0[&content]);
                    verified.files += 1;
                    verified.bytes += bytes.len();
                }
            }
        }
    }
}

fn tip_files(state: &Value, tip: &Value) -> Value {
    state["snapshots"][tip.as_str().unwrap()]["files"].clone()
}

fn edited(guest: &Guest, base: &Value) -> Value {
    let mut files = tip_files(base, &base["tip"]);
    for (path, fixture) in baseline::EDITS {
        let bytes = guest.fixture(fixture);
        files[path] = json!(["0644", Hash::of_bytes(&bytes), bytes.len()]);
    }
    files
}

fn without(state: &Value, fields: &[&str]) -> Value {
    let mut state = state.clone();
    for field in fields {
        state.as_object_mut().unwrap().remove(*field);
    }
    state
}

fn committed(guest: &Guest, base: &Value, state: &Value, candidate: &Value) {
    assert_eq!(state["tip"], *candidate);
    assert_eq!(state["staging"], json!({}));
    assert_eq!(state["branch"], base["branch"]);
    let mut refs = base["refs"].clone();
    refs[REMOTE_REF] = candidate.clone();
    assert_eq!(state["refs"], refs);
    let snapshot = &state["snapshots"][candidate.as_str().unwrap()];
    assert_eq!(snapshot["parents"], json!([base["tip"]]));
    assert_eq!(tip_files(state, candidate), edited(guest, base));
    for (id, known) in base["snapshots"].as_object().unwrap() {
        assert_eq!(state["snapshots"][id], *known);
    }
}

fn remote_tip(site: &Site, directory: &str) -> Value {
    let remote = LocalFsRemote::open(site.base().join(directory));
    json!(crate::remote::RemoteBackend::get_ref(&remote, REMOTE_REF).unwrap())
}

fn clone_matches(
    site: &Site,
    directory: &str,
    base: &Value,
    tip: &Value,
    known: &Fixtures,
) -> Verified {
    let scratch = tempfile::tempdir().unwrap();
    let url = format!("file://{}", site.base().join(directory).display());
    let target = scratch.path().join("clone");
    let (repo, _) = TalosRepo::clone_local_remote(&url, target, BRANCH, false).unwrap();
    let state = describe(&repo);
    assert_eq!(state["tip"], *tip);
    let id = tip.as_str().unwrap();
    assert_eq!(state["snapshots"][id], base["snapshots"][id]);
    let mut verified = Verified::default();
    known.history(&repo, &mut verified);
    verified
}

fn tag_matches(site: &Site, base: &Value, known: &Fixtures) -> Verified {
    let scratch = tempfile::tempdir().unwrap();
    let mut repo = TalosRepo::init(scratch.path(), true).unwrap();
    let url = format!("file://{}", site.base().join("remote").display());
    repo.remote_add("origin", &url, None, None).unwrap();
    repo.fetch_local_remote_tag("origin", TAG, false).unwrap();
    let find = |tags: &Value| {
        let tags = tags.as_array().unwrap();
        tags.iter().find(|tag| tag["name"] == TAG).unwrap().clone()
    };
    assert_eq!(find(&json!(repo.tag_list().unwrap())), find(&base["tags"]));
    let mut verified = Verified::default();
    known.history(&repo, &mut verified);
    verified
}

fn recovery_records(site: &Site) -> Vec<Value> {
    fs::read_dir(site.base().join("remote/.talos-sync/recovery"))
        .unwrap()
        .map(|entry| serde_json::from_slice(&fs::read(entry.unwrap().path()).unwrap()).unwrap())
        .collect()
}

fn displaced_history(
    site: &Site,
    base: &Value,
    previous: &Value,
    published: &Value,
    known: &Fixtures,
) -> Verified {
    assert!(
        recovery_records(site).iter().any(|record| {
            record["ref"] == REMOTE_REF
                && record["previous"] == *previous
                && record["target"] == base["tip"]
        }),
        "the lease recovery record does not name the displaced revision and its replacement"
    );
    let id = Hash::from_hex(previous.as_str().unwrap()).unwrap();
    let remote = LocalFsRemote::open(site.base().join("remote"));
    let scratch = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(scratch.path(), true).unwrap();
    let acquired = download_revision(&repo, &remote, "origin", BRANCH, id, false)
        .expect("the displaced revision must be fetchable from the remote");
    assert_eq!(acquired.report.snapshot_id, id);
    repo.record_remote_ref("origin", BRANCH, None, &id).unwrap();
    assert_eq!(describe(&repo)["snapshots"], published["snapshots"]);
    let mut verified = Verified::default();
    known.history(&repo, &mut verified);
    verified
}

pub(super) fn check_rolled_back_workspace(guest: &Guest, root: &Path) {
    for (path, fixture) in baseline::EDITS
        .into_iter()
        .chain([(baseline::INDEPENDENT_EDIT, "independent.txt")])
    {
        assert_eq!(
            fs::read(root.join(path)).unwrap_or_else(|error| panic!("workspace {path}: {error}")),
            guest.fixture(fixture),
            "workspace {path}"
        );
    }
}

pub(super) fn check(
    guest: &Guest,
    site: &Site,
    repo: &TalosRepo,
    expected: &Value,
    known: &Fixtures,
) -> (Value, Verified) {
    let base = &expected["baseline"];
    let output = &expected["output"];
    let state = describe(repo);
    let mut verified = Verified::default();
    let mut selected = state["tip"].clone();
    match guest.case.as_str() {
        "C01" | "C02" | "C03" | "C04" | "C05" | "C07" | "C10" | "C11" | "C12" => {
            assert_eq!(state, *base);
        }
        "C06" | "C15" => {
            assert_eq!(state, *base);
            let id = Hash::from_hex(output["chunk"].as_str().unwrap()).unwrap();
            let bytes = guest.fixture("fresh-small.bin");
            assert_eq!(id, Hash::of_bytes(&bytes));
            assert_eq!(repo.chunks.get(&id).unwrap(), bytes);
        }
        "C08" => {
            assert_eq!(without(&state, &["layouts"]), without(base, &["layouts"]));
            let mut layouts = base["layouts"].clone();
            let content = output["content"].as_str().unwrap();
            assert_ne!(layouts[content], output["layout"]);
            layouts[content] = output["layout"].clone();
            assert_eq!(state["layouts"], layouts);
        }
        "C09" => {
            let changed = ["layouts", "staging"];
            assert_eq!(without(&state, &changed), without(base, &changed));
            let mut staging = base["staging"].clone();
            staging["fresh.bin"] = json!([output["artifact"], "0644"]);
            assert_eq!(state["staging"], staging);
            let id = Hash::from_hex(output["artifact"].as_str().unwrap()).unwrap();
            assert_eq!(
                repo.read_artifact_bytes(&id).unwrap(),
                guest.fixture("fresh.bin")
            );
        }
        "C13" => committed(guest, base, &state, &expected["candidate"]["candidate"]),
        "C14" | "C23" | "control-complete" => committed(guest, base, &state, &output["candidate"]),
        "C16" | "C17" | "C18" | "C19" => {
            let previous = &base["refs"][format!("refs/remotes/origin/{BRANCH}")];
            selected = remote_tip(site, "remote");
            let allowed = match guest.case.as_str() {
                "C16" | "C17" => vec![previous],
                "C18" => vec![previous, &base["tip"]],
                _ => vec![&base["tip"]],
            };
            assert!(
                allowed.contains(&&selected),
                "unexpected remote tip {selected}"
            );
            if guest.case == "C19" {
                let tracking = format!("refs/remotes/origin/{BRANCH}");
                assert_eq!(state["refs"][tracking], base["tip"]);
            } else {
                assert_eq!(state, *base);
            }
            let source = if selected == *previous {
                &expected["published"]
            } else {
                base
            };
            verified = clone_matches(site, "remote", source, &selected, known);
            if matches!(guest.case.as_str(), "C17" | "C19") {
                let displaced =
                    displaced_history(site, base, previous, &expected["published"], known);
                verified.files += displaced.files;
                verified.bytes += displaced.bytes;
            }
        }
        "C20" => {
            assert_eq!(state, *base);
            verified = tag_matches(site, base, known);
        }
        "C21" => {
            assert_eq!(state, *base);
            selected = remote_tip(site, "ssh");
            assert_eq!(selected, base["tip"]);
            verified = clone_matches(site, "ssh", base, &selected, known);
        }
        "C25" | "C26" | "C27" | "C28" => {
            assert_eq!(state, *base);
            transfers::check_chunks(guest, repo, &mut verified, false);
        }
        "C29" | "C30" | "C31" | "C32" | "C33" => {
            if guest.case == "C33" {
                assert_eq!(
                    output["candidate"], expected["source_tip"],
                    "the prepared publication tip must match the returned revision"
                );
                committed(guest, base, &state, &expected["source_tip"]);
            } else if guest.case == "C32" {
                transfers::check_index(guest, repo, base, &state);
            } else {
                assert_eq!(state, *base);
            }
            transfers::check_chunks(guest, repo, &mut verified, true);
        }
        "C22" | "C34" => {
            let tracking = format!("refs/remotes/origin/{BRANCH}");
            selected = state["refs"][&tracking].clone();
            let intended = &expected["source_tip"];
            assert_eq!(
                output["candidate"], *intended,
                "fetch returned an unexpected source tip"
            );
            assert_eq!(selected, *intended);
            assert_eq!(state["snapshots"], expected["published"]["snapshots"]);
            assert_eq!(state["refs"], json!({ tracking: selected }));
            assert_eq!(state["tip"], base["tip"]);
        }
        "C24" => {
            assert_eq!(state, *base);
            let hydrated = fs::read(repo.root.join("data.bin")).unwrap();
            assert_eq!(hydrated, guest.fixture("data.bin"));
            verified.files += 1;
            verified.bytes += hydrated.len();
            let stat = repo.index.get_working_stat("data.bin").unwrap().unwrap();
            assert!(stat.hydrated);
        }
        case => panic!("no expectation for case '{case}'"),
    }
    (selected, verified)
}

pub(super) fn deferred(repo: &TalosRepo, expected: &Value) -> BTreeSet<String> {
    let mut deferred: BTreeSet<String> =
        serde_json::from_value(expected["deferred"].clone()).unwrap();
    if expected["case_id"] == "C24" {
        let tree = repo.snapshot_tree("HEAD").unwrap();
        let entry = tree.entries.iter().find(|entry| entry.path == "data.bin");
        let content = repo.get_artifact(&entry.unwrap().artifact_id).unwrap();
        for chunk in repo
            .load_layout(&content.content_hash)
            .unwrap()
            .referenced_chunks()
        {
            assert!(deferred.remove(&format!("chunk {chunk}")));
        }
    }
    deferred
}
