use super::*;
use crate::index::TagInfo;
use crate::objects::{Artifact, Derivation, Snapshot, Tree};
use std::collections::BTreeSet;
use std::io::{Seek, Write};
use std::process::{Command, Output, Stdio};

#[derive(Debug)]
pub struct SshRemote {
    host: String,
    port: Option<u16>,
    path: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Exists {
        key: String,
    },
    Get {
        key: String,
    },
    Put {
        key: String,
    },
    ListRefs,
    GetRef {
        name: String,
    },
    GetTag {
        name: String,
    },
    PutTag {
        tag: TagInfo,
    },
    Publish {
        name: String,
        expected: Option<Hash>,
        target: Hash,
        actor: Option<String>,
    },
}

fn invalid(message: impl Into<String>) -> TalosError {
    TalosError::InvalidOperation(message.into())
}

impl SshRemote {
    pub fn open(url: &str) -> Result<Self> {
        let syntax = || invalid("expected ssh://[user@]host[:port]/absolute/path");
        let (authority, path) = url
            .strip_prefix("ssh://")
            .and_then(|s| s.split_once('/'))
            .ok_or_else(syntax)?;
        if path.is_empty()
            || path.contains(['\0', '\r', '\n', '\\', '?', '#'])
            || path.split('/').any(|part| matches!(part, "." | ".."))
        {
            return Err(syntax());
        }
        let (user, host) = authority
            .split_once('@')
            .map_or((None, authority), |(u, h)| (Some(u), h));
        let identifier = |text: &str| {
            !text.is_empty()
                && !text.starts_with('-')
                && text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        };
        if user.is_some_and(|u| !identifier(u)) {
            return Err(syntax());
        }
        let (host, port) = if let Some(ip) = host.strip_prefix('[') {
            let (ip, suffix) = ip.split_once(']').ok_or_else(syntax)?;
            ip.parse::<std::net::Ipv6Addr>().map_err(|_| syntax())?;
            let port = if suffix.is_empty() {
                None
            } else {
                Some(suffix.strip_prefix(':').ok_or_else(syntax)?)
            };
            (ip, port)
        } else {
            let (name, port) = host
                .split_once(':')
                .map_or((host, None), |(h, p)| (h, Some(p)));
            if !identifier(name) {
                return Err(syntax());
            }
            (name, port)
        };
        let port = port
            .map(str::parse::<u16>)
            .transpose()
            .map_err(|_| syntax())?;
        if port == Some(0) {
            return Err(syntax());
        }
        let host = user.map_or_else(|| host.to_owned(), |user| format!("{user}@{host}"));
        Ok(Self {
            host,
            port,
            path: format!("/{path}"),
        })
    }

    fn output(&self, request: &Request, bytes: &[u8]) -> Result<Output> {
        let mut input = tempfile::tempfile()?;
        serde_json::to_writer(&mut input, request)?;
        input.write_all(b"\n")?;
        input.write_all(bytes)?;
        input.rewind()?;
        let mut cmd = Command::new("ssh");
        cmd.args([
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
        ]);
        if let Some(port) = self.port {
            cmd.args(["-p", &port.to_string()]);
        }
        let quoted = self.path.replace('\'', "'\"'\"'");
        Ok(cmd
            .args([
                "--",
                &self.host,
                &format!(
                    "talos remote ssh-serve '/{0}'",
                    quoted.trim_start_matches('/')
                ),
            ])
            .stdin(Stdio::from(input))
            .output()?)
    }

    fn command_error(&self, output: &Output) -> TalosError {
        invalid(format!(
            "SSH remote {}: {}",
            self.host,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }

    fn execute(&self, request: Request, bytes: &[u8]) -> Result<Vec<u8>> {
        let output = self.output(&request, bytes)?;
        if !output.status.success() {
            return Err(self.command_error(&output));
        }
        Ok(output.stdout)
    }

    fn publish(&self, request: Request, reference: &str) -> Result<()> {
        let output = self.output(&request, &[])?;
        let failure = if output.status.success() {
            match serde_json::from_slice::<()>(&output.stdout) {
                Ok(()) => return Ok(()),
                Err(error) => error.to_string(),
            }
        } else if matches!(output.status.code(), Some(255) | None) {
            self.command_error(&output).to_string()
        } else {
            return Err(self.command_error(&output));
        };
        let observation = match self.get_ref(reference) {
            Ok(Some(tip)) => format!("observed {reference} at {tip}"),
            Ok(None) => format!("observed {reference} absent"),
            Err(error) => format!("could not reread {reference}: {error}"),
        };
        Err(invalid(format!(
            "SSH publication reply unavailable: {failure}; {observation}"
        )))
    }

    fn response<T: serde::de::DeserializeOwned>(&self, request: Request) -> Result<T> {
        Ok(serde_json::from_slice(&self.execute(request, &[])?)?)
    }
}

impl RemoteBackend for SshRemote {
    fn exists(&self, key: &str) -> Result<bool> {
        self.response(Request::Exists { key: key.into() })
    }

    fn get(&self, key: &str) -> Result<Vec<u8>> {
        self.execute(Request::Get { key: key.into() }, &[])
    }

    fn put(&self, key: &str, data: &[u8]) -> Result<()> {
        self.execute(Request::Put { key: key.into() }, data)?;
        Ok(())
    }

    fn list_refs(&self) -> Result<BTreeMap<String, Hash>> {
        self.response(Request::ListRefs)
    }

    fn get_ref(&self, name: &str) -> Result<Option<Hash>> {
        self.response(Request::GetRef { name: name.into() })
    }

    fn get_tag(&self, name: &str) -> Result<Option<TagInfo>> {
        self.response(Request::GetTag { name: name.into() })
    }

    fn put_tag(&self, tag: &TagInfo) -> Result<()> {
        self.publish(
            Request::PutTag { tag: tag.clone() },
            &format!("refs/tags/{}", tag.name),
        )
    }

    fn supports_conditional_refs(&self) -> bool {
        true
    }

    fn compare_and_swap_ref(
        &self,
        name: &str,
        expected: Option<&Hash>,
        target: &Hash,
        actor: Option<&str>,
    ) -> Result<()> {
        self.publish(
            Request::Publish {
                name: name.into(),
                expected: expected.copied(),
                target: *target,
                actor: actor.map(str::to_owned),
            },
            name,
        )
    }
}

fn validated_blob(key: &str) -> Result<(&str, Hash)> {
    let (kind, rest) = key
        .split_once('/')
        .ok_or_else(|| invalid("invalid SSH blob key"))?;
    let (shard, hash) = rest
        .split_once('/')
        .ok_or_else(|| invalid("invalid SSH blob key"))?;
    let id = Hash::from_hex(hash)?;
    if !matches!(kind, "objects" | "chunks" | "layouts")
        || hash != id.to_hex()
        || shard != &hash[..2]
    {
        return Err(invalid("invalid SSH blob key"));
    }
    Ok((kind, id))
}

pub fn serve_ssh(root: &std::path::Path, input: &[u8]) -> Result<Vec<u8>> {
    if !root.is_absolute() {
        return Err(invalid("SSH CAS storage path must be absolute"));
    }
    let boundary = input
        .iter()
        .take(32 * 1024)
        .position(|b| *b == b'\n')
        .ok_or_else(|| invalid("missing SSH request header"))?;
    let request: Request = serde_json::from_slice(&input[..boundary])?;
    let payload = &input[boundary + 1..];
    if !matches!(request, Request::Put { .. }) && !payload.is_empty() {
        return Err(invalid("unexpected SSH request payload"));
    }
    let remote = LocalFsRemote::open(root.to_path_buf());
    let response = match request {
        Request::Exists { key } => {
            validated_blob(&key)?;
            serde_json::to_vec(&remote.exists(&key)?)?
        }
        Request::Get { key } => {
            validated_blob(&key)?;
            remote.get(&key)?
        }
        Request::Put { key } => {
            validated_blob(&key)?;
            remote.put(&key, payload)?;
            b"null".to_vec()
        }
        Request::ListRefs => serde_json::to_vec(&remote.list_refs()?)?,
        Request::GetRef { name } => serde_json::to_vec(&remote.get_ref(&name)?)?,
        Request::GetTag { name } => serde_json::to_vec(&remote.get_tag(&name)?)?,
        Request::PutTag { tag } => {
            check_tip(&remote, &tag.target, None)?;
            remote.put_tag(&tag)?;
            b"null".to_vec()
        }
        Request::Publish {
            name,
            expected,
            target,
            actor,
        } => {
            if actor.is_some() && matches!(name.as_str(), "refs/heads/main" | "refs/heads/master") {
                return Err(invalid(
                    "force-with-lease is disabled on protected branches",
                ));
            }
            if remote.get_ref(&name)? != expected {
                return Err(invalid(format!("remote ref '{name}' changed during push")));
            }
            check_tip(
                &remote,
                &target,
                if actor.is_none() { expected } else { None },
            )?;
            remote.compare_and_swap_ref(&name, expected.as_ref(), &target, actor.as_deref())?;
            b"null".to_vec()
        }
    };
    Ok(response)
}

fn check_tip(remote: &LocalFsRemote, target: &Hash, expected_ancestor: Option<Hash>) -> Result<()> {
    let mut pending = vec![*target];
    let mut visited = BTreeSet::new();
    let mut artifacts = BTreeSet::new();
    let mut documents = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !visited.insert(id) {
            continue;
        }
        let snapshot: Snapshot = object(remote, &id, "snapshot")?;
        pending.extend(snapshot.parents);
        let tree: Tree = object(remote, &snapshot.tree_id, "tree")?;
        documents.extend([object_key(&id), object_key(&snapshot.tree_id)]);
        artifacts.extend(tree.entries.into_iter().map(|entry| entry.artifact_id));
        for id in snapshot.derivations {
            let record: Derivation = object(remote, &id, "derivation")?;
            documents.insert(object_key(&id));
            artifacts.extend(
                record
                    .inputs
                    .into_values()
                    .chain(record.outputs.into_values()),
            );
        }
    }
    if expected_ancestor.is_some_and(|id| !visited.contains(&id)) {
        return Err(invalid("SSH publication would be non-fast-forward"));
    }
    let mut layouts = BTreeSet::new();
    let mut required = BTreeSet::new();
    for id in artifacts {
        let artifact: Artifact = object(remote, &id, "artifact")?;
        documents.insert(object_key(&id));
        if !layouts.insert(artifact.content_hash) {
            continue;
        }
        let raw = remote.get(&layout_key(&artifact.content_hash))?;
        let layout: crate::cas::Layout = serde_json::from_slice(&raw)?;
        layout.validate()?;
        if layout.content_hash != artifact.content_hash || layout.size_bytes != artifact.size_bytes
        {
            return Err(invalid("SSH layout does not match artifact"));
        }
        for chunk in layout.referenced_chunks() {
            if !remote.exists(&chunk_key(&chunk))? {
                return Err(invalid(format!("missing required SSH chunk {chunk}")));
            }
            required.insert(chunk_key(&chunk));
        }
        documents.insert(layout_key(&artifact.content_hash));
    }
    for keys in [required, documents] {
        remote.confirm_keys(&keys.into_iter().collect::<Vec<_>>())?;
    }
    Ok(())
}

fn object<T: serde::de::DeserializeOwned>(
    remote: &LocalFsRemote,
    id: &Hash,
    kind: &str,
) -> Result<T> {
    let raw = remote.get(&object_key(id))?;
    let value: serde_json::Value = serde_json::from_slice(&raw)?;
    if Hash::of_bytes(&raw) != *id || value["type"] != kind {
        return Err(invalid(format!("invalid SSH {kind} object {id}")));
    }
    Ok(serde_json::from_slice(&raw)?)
}
