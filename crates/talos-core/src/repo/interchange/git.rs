use super::*;
use crate::index::TagInfo;
use crate::repo::history::validate_ref_name;

mod metadata;
mod trees;
use metadata::{export_identity, git_identity, import_git_tag};

#[derive(Default, Serialize)]
pub struct GitReport {
    commits: BTreeMap<String, String>,
    refs: BTreeMap<String, String>,
    losses: BTreeSet<String>,
}

fn text(bytes: &[u8]) -> Result<&str> {
    std::str::from_utf8(bytes).map_err(|_| invalid("Git metadata or path is not UTF-8"))
}

fn git_at(root: &Path) -> Command {
    let mut command = Command::new("git");
    for (name, _) in
        std::env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("GIT_"))
    {
        command.env_remove(name);
    }
    command
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "--no-replace-objects",
            "-c",
            "core.hooksPath=/dev/null",
            "-C",
        ])
        .arg(root);
    command
}

fn git(root: &Path, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
    run(git_at(root).args(args), input)
}

impl TalosRepo {
    pub fn import_git(source: &Path, destination: &Path) -> Result<GitReport> {
        let source = source.canonicalize()?;
        let shallow = git(&source, &["rev-parse", "--is-shallow-repository"], &[])?;
        if text(&shallow)?.trim() == "true" {
            return Err(invalid(
                "cannot import a shallow Git repository; run git fetch --unshallow first",
            ));
        }
        let head = text(&git(&source, &["rev-parse", "--verify", "HEAD"], &[])?)?
            .trim()
            .to_owned();
        let symbolic = captured(git_at(&source).args(["symbolic-ref", "-q", "HEAD"]), &[])?;
        let head_ref = if symbolic.status.success() {
            text(&symbolic.stdout)?
                .trim()
                .strip_prefix("refs/heads/")
                .map(str::to_owned)
        } else {
            None
        };
        new_directory(destination, |root| {
            let repo = Self::init(root, true)?;
            fs::remove_file(root.join(".talosignore"))?;
            let mut report = GitReport::default();
            let refs = git(
                &source,
                &[
                    "for-each-ref",
                    "--format=%(refname)%00%(objectname)%00%(objecttype)",
                    "refs/heads",
                    "refs/tags",
                ],
                &[],
            )?;
            let mut branches = Vec::new();
            let mut tags = Vec::new();
            let mut tips = vec![head.clone()];
            for line in text(&refs)?.lines() {
                let fields: Vec<_> = line.split('\0').collect();
                let [name, id, kind] = fields.as_slice() else {
                    return Err(invalid("malformed Git reference listing"));
                };
                if let Some(branch) = name.strip_prefix("refs/heads/") {
                    validate_ref_name(branch)?;
                    tips.push((*id).into());
                    branches.push((branch.to_owned(), (*id).to_owned()));
                } else if let Some(tag) = name.strip_prefix("refs/tags/") {
                    validate_ref_name(tag)?;
                    if let Some((commit, annotation)) = import_git_tag(&source, id, kind)? {
                        tips.push(commit.clone());
                        tags.push((tag.to_owned(), commit, annotation));
                    } else {
                        report.losses.insert(format!(
                            "Git tag '{tag}' does not directly target a commit; omitted"
                        ));
                    }
                }
            }
            let order = tips.join("\n");
            if head_ref.as_ref().is_some_and(|name| {
                !branches
                    .iter()
                    .any(|(branch, oid)| branch == name && oid == &head)
            }) {
                return Err(invalid(
                    "Git HEAD changed during reference discovery; retry the import",
                ));
            }
            let commits = git(
                &source,
                &["rev-list", "--reverse", "--topo-order", "--stdin"],
                order.as_bytes(),
            )?;
            let mut mapped = BTreeMap::<String, Hash>::new();
            let mut ids = BTreeSet::new();
            for oid in text(&commits)?.lines() {
                let snapshot = repo.import_git_commit(&source, oid, &mapped, &mut report.losses)?;
                if !ids.insert(snapshot) {
                    report.losses.insert(format!(
                        "Git commit {oid} maps to an existing equivalent Talos snapshot"
                    ));
                }
                mapped.insert(oid.to_owned(), snapshot);
            }
            repo.transition(|work| {
                for (branch, oid) in &branches {
                    let reference = format!("refs/heads/{branch}");
                    let target = imported_snapshot(&mapped, oid)?;
                    repo.confirm_snapshot(&target, Scope::Local)?;
                    repo.run_validators(&target, &repo.objects.get(&target)?, "git-import")?;
                    repo.index.set_ref_logged(
                        &reference,
                        &target,
                        &repo.effective_author(),
                        "git_import",
                        oid,
                    )?;
                    report.refs.insert(reference, target.to_hex());
                }
                for (name, oid, annotation) in tags {
                    let tag = TagInfo {
                        name,
                        target: imported_snapshot(&mapped, &oid)?,
                        annotation,
                    };
                    repo.confirm_snapshot(&tag.target, Scope::Local)?;
                    repo.index.import_tag(&tag, &repo.effective_author())?;
                    report
                        .refs
                        .insert(format!("refs/tags/{}", tag.name), tag.target.to_hex());
                }
                let target = imported_snapshot(&mapped, &head)?;
                repo.replace_tree(work, &repo.entries(Some(target))?, false, false)?;
                repo.publish_head(head_ref.as_deref(), target, "git_import")?;
                Ok(())
            })?;
            report.commits = mapped
                .into_iter()
                .map(|(oid, id)| (oid, id.to_hex()))
                .collect();
            report.losses.insert("Git reflogs, notes, config and non-head/tag refs are omitted; commit signatures and separate committer data are not represented".into());
            Ok(report)
        })
    }

    fn import_git_commit(
        &self,
        root: &Path,
        oid: &str,
        mapped: &BTreeMap<String, Hash>,
        losses: &mut BTreeSet<String>,
    ) -> Result<Hash> {
        let raw = git(root, &["cat-file", "commit", oid], &[])?;
        let raw = text(&raw)?;
        let (header, message) = raw
            .split_once("\n\n")
            .ok_or_else(|| invalid("missing Git commit header"))?;
        let mut parents = Vec::new();
        let mut author = None;
        for line in header.lines() {
            if let Some(parent) = line.strip_prefix("parent ") {
                parents.push(imported_snapshot(mapped, parent)?);
            }
            if let Some(identity) = line.strip_prefix("author ") {
                author = Some(git_identity(identity)?);
            }
        }
        let (author, timestamp) = author.ok_or_else(|| invalid("missing Git commit author"))?;
        let tree_id = self.import_git_tree(root, oid, losses)?;
        let snapshot = Snapshot {
            obj_type: "snapshot".into(),
            parents,
            tree_id,
            derivations: vec![],
            gate_summary: GateSummary::default(),
            author,
            actor_type: ActorType::Human,
            timestamp,
            message: message.into(),
            tags: vec![],
        };
        let id = self.objects.put(&snapshot)?;
        self.index.insert_snapshot(&id, &snapshot)?;
        Ok(id)
    }

    pub fn export_git(&self, destination: &Path) -> Result<GitReport> {
        let _guard = self.write_lock()?;
        let branches = self.branch_list()?;
        let tags = self.tag_list()?;
        let (head, head_id) = self.read_head()?;
        let mut pending: Vec<_> = branches
            .iter()
            .map(|branch| (branch.target, false))
            .chain(tags.iter().map(|tag| (tag.target, false)))
            .chain(head_id.map(|id| (id, false)))
            .collect();
        new_directory(destination, |root| {
            git(
                root,
                &["init", "--bare", "--template=", "--initial-branch=main"],
                &[],
            )?;
            let mut report = GitReport::default();
            let mut mapped = BTreeMap::new();
            while let Some((id, ready)) = pending.pop() {
                if mapped.contains_key(&id) {
                    continue;
                }
                let snapshot: Snapshot = self.objects.get(&id)?;
                if ready {
                    let oid =
                        self.export_git_commit(root, &snapshot, &mapped, &mut report.losses)?;
                    mapped.insert(id, oid);
                } else {
                    pending.push((id, true));
                    pending.extend(snapshot.parents.into_iter().map(|id| (id, false)));
                }
            }
            for branch in branches {
                let reference = format!("refs/heads/{}", branch.name);
                let target = exported_commit(&mapped, &branch.target)?;
                git(root, &["update-ref", &reference, target], &[])?;
                report.refs.insert(reference, target.to_owned());
            }
            for tag in tags {
                let reference = format!("refs/tags/{}", tag.name);
                let target = exported_commit(&mapped, &tag.target)?;
                let oid = if let Some(tag_data) = tag.annotation {
                    let identity = export_identity(&tag_data.creator, &tag_data.created_at)?;
                    let raw = format!(
                        "object {target}\ntype commit\ntag {}\ntagger {identity}\n\n{}",
                        tag.name, tag_data.message
                    );
                    export_raw(root, "tag", raw.as_bytes())?
                } else {
                    target.to_owned()
                };
                git(root, &["update-ref", &reference, &oid], &[])?;
                report.refs.insert(reference, oid);
            }
            if let Some(head) = head {
                git(
                    root,
                    &["symbolic-ref", "HEAD", &format!("refs/heads/{head}")],
                    &[],
                )?;
            } else if let Some(id) = head_id {
                git(
                    root,
                    &[
                        "update-ref",
                        "--no-deref",
                        "HEAD",
                        exported_commit(&mapped, &id)?,
                    ],
                    &[],
                )?;
            }
            fs::remove_file(root.join("index")).or_else(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(error)
                }
            })?;
            report.commits = mapped
                .into_iter()
                .map(|(id, oid)| (id.to_hex(), oid))
                .collect();
            report.losses.insert("Talos storage codecs, hydration, actor type, gates, derivations, signatures, locks and audit receipts are not Git commit data; use a Talos bundle to retain release data".into());
            Ok(report)
        })
    }

    fn export_git_commit(
        &self,
        root: &Path,
        snap: &Snapshot,
        mapped: &BTreeMap<Hash, String>,
        losses: &mut BTreeSet<String>,
    ) -> Result<String> {
        let tree = self.export_git_tree(root, &snap.tree_id, losses)?;
        let mut raw = format!("tree {tree}\n");
        for parent in &snap.parents {
            raw.push_str(&format!("parent {}\n", exported_commit(mapped, parent)?));
        }
        let identity = export_identity(&snap.author, &snap.timestamp)?;
        raw.push_str(&format!(
            "author {identity}\ncommitter {identity}\n\n{}",
            snap.message
        ));
        export_raw(root, "commit", raw.as_bytes())
    }
}

fn imported_snapshot(mapped: &BTreeMap<String, Hash>, oid: &str) -> Result<Hash> {
    mapped.get(oid).copied().ok_or_else(|| {
        invalid(format!(
            "unmapped Git commit {oid}; import a complete Git repository"
        ))
    })
}

fn exported_commit<'a>(mapped: &'a BTreeMap<Hash, String>, id: &Hash) -> Result<&'a str> {
    mapped.get(id).map(String::as_str).ok_or_else(|| {
        invalid(format!(
            "unmapped Talos snapshot {id}; export complete snapshot history"
        ))
    })
}

fn export_raw(root: &Path, kind: &str, input: &[u8]) -> Result<String> {
    Ok(text(&git(
        root,
        &["hash-object", "-t", kind, "-w", "--stdin"],
        input,
    )?)?
    .trim()
    .to_owned())
}
