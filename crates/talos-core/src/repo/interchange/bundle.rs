use super::*;
use crate::index::TagInfo;
use std::io::{BufReader, BufWriter, Read};

const MAGIC: &[u8] = b"TALOS-BUNDLE-v1\n";
const MAX_RECORD: u64 = 128 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    snapshot: Hash,
    tag: Option<TagInfo>,
    signature: Option<SignatureRecord>,
    snapshot_signature: Option<SignatureRecord>,
    inventory: SyncInventory,
}

impl TalosRepo {
    pub fn create_bundle(&self, rev: &str, output: &Path) -> Result<Hash> {
        let _guard = self.write_lock()?;
        let inventory = self.collect_sync_inventory(rev)?;
        let snapshot = inventory.snapshot_id;
        let tag_name = rev.strip_prefix("refs/tags/").unwrap_or(rev);
        let tag = self
            .tag_list()?
            .into_iter()
            .find(|tag| tag.name == tag_name && tag.target == snapshot);
        let signature = tag
            .as_ref()
            .map(|tag| self.release_signature("tag", &tag.name))
            .transpose()?
            .flatten();
        let snapshot_signature = self.release_signature("snapshot", &snapshot.to_hex())?;
        let manifest = Manifest {
            snapshot,
            tag,
            signature,
            snapshot_signature,
            inventory,
        };
        output_file(output, |file| {
            let mut writer = BufWriter::new(file);
            writer.write_all(MAGIC)?;
            let mut checksum = blake3::Hasher::new();
            write_record(&mut writer, &mut checksum, &serde_json::to_vec(&manifest)?)?;
            for (kind, ids) in records(&manifest.inventory) {
                for id in ids {
                    let raw = self.export_raw_blob(kind, id)?;
                    write_record(&mut writer, &mut checksum, &raw)?;
                }
            }
            writer.write_all(checksum.finalize().as_bytes())?;
            writer.flush()?;
            Ok(())
        })?;
        Ok(snapshot)
    }

    pub fn verify_bundle(input: &Path) -> Result<Hash> {
        let directory = tempfile::tempdir()?;
        let repo = Self::init(directory.path(), true)?;
        Ok(repo.read_bundle(input)?.snapshot)
    }

    pub fn restore_bundle(input: &Path, dest: &Path) -> Result<Hash> {
        new_directory(dest, |directory| {
            let repo = Self::init(directory, true)?;
            fs::remove_file(directory.join(".talosignore"))?;
            let manifest = repo.read_bundle(input)?;
            repo.integrate_fast_forward("main", manifest.snapshot, false)?;
            if let Some(tag) = manifest.tag {
                repo.import_remote_tag(&tag)?;
                if let Some(signature) = manifest.signature {
                    repo.store_signature("tag", &tag.name, &signature)?;
                }
            }
            if let Some(signature) = manifest.snapshot_signature {
                repo.store_signature("snapshot", &manifest.snapshot.to_hex(), &signature)?;
            }
            Ok(manifest.snapshot)
        })
    }

    fn read_bundle(&self, input: &Path) -> Result<Manifest> {
        let mut reader = BufReader::new(File::open(input)?);
        let mut magic = [0; MAGIC.len()];
        reader.read_exact(&mut magic).map_err(bundle_read_error)?;
        if magic != MAGIC {
            return Err(invalid("invalid bundle header or unsupported version"));
        }
        let mut checksum = blake3::Hasher::new();
        let manifest: Manifest = serde_json::from_slice(&read_record(&mut reader, &mut checksum)?)?;
        if manifest.snapshot != manifest.inventory.snapshot_id
            || manifest
                .tag
                .as_ref()
                .is_some_and(|tag| tag.target != manifest.snapshot)
            || (manifest.signature.is_some() && manifest.tag.is_none())
        {
            return Err(invalid("inconsistent bundle manifest"));
        }
        for (kind, ids) in records(&manifest.inventory) {
            if !ids.windows(2).all(|pair| pair[0] < pair[1]) {
                return Err(invalid("unordered or duplicate bundle keys"));
            }
            for id in ids {
                self.import_raw_blob(kind, id, &read_record(&mut reader, &mut checksum)?)?;
            }
        }
        let mut expected = [0; 32];
        reader
            .read_exact(&mut expected)
            .map_err(bundle_read_error)?;
        if checksum.finalize().as_bytes() != &expected || reader.read(&mut [0])? != 0 {
            return Err(invalid(
                "bundle checksum mismatch or unexpected trailing bytes",
            ));
        }
        let inventory = self.collect_sync_inventory(&manifest.snapshot.to_hex())?;
        if inventory.snapshots != manifest.inventory.snapshots
            || inventory.lazy_chunks != manifest.inventory.lazy_chunks
            || records(&inventory) != records(&manifest.inventory)
        {
            return Err(invalid("bundle inventory does not match the release graph"));
        }
        for snapshot in inventory.snapshots {
            self.index_imported_snapshot(&snapshot)?;
            for id in self.objects.get::<Snapshot>(&snapshot)?.derivations {
                self.index_imported_derivation(&id)?;
            }
        }
        let checked = Self::fsck(&self.root)?;
        if !checked.errors.is_empty() {
            return Err(invalid(format!(
                "bundle integrity failure: {}",
                checked.errors.into_iter().collect::<Vec<_>>().join("; ")
            )));
        }
        Ok(manifest)
    }

    pub fn archive_snapshot(&self, rev: &str, output: &Path) -> Result<Hash> {
        let directory = tempfile::tempdir()?;
        let id = self.resolve_rev(rev)?;
        self.export_tree(&id, directory.path())?;
        output_file(output, |file| {
            let response = Command::new("tar")
                .args(["-cf", "-", "-C"])
                .arg(directory.path())
                .arg(".")
                .stdout(Stdio::from(file.try_clone()?))
                .output()?;
            if !response.status.success() {
                return Err(invalid(format!(
                    "tar failed: {}",
                    String::from_utf8_lossy(&response.stderr)
                )));
            }
            Ok(())
        })?;
        Ok(id)
    }

    pub(super) fn export_tree(&self, id: &Hash, directory: &Path) -> Result<()> {
        let snap: Snapshot = self.objects.get(id)?;
        let tree: Tree = self.objects.get(&snap.tree_id)?;
        let mut decoder = PolyMeshDecoder::default();
        let mut links = BTreeMap::new();
        for entry in tree.entries {
            portable_path(&entry.path)?;
            if entry.mode == "120000" {
                let bytes = self.read_artifact_bytes(&entry.artifact_id)?;
                links.insert(entry.path, bytes);
                continue;
            }
            if !matches!(entry.mode.as_str(), "0644" | "0755") {
                return Err(invalid(format!(
                    "unsupported tree mode {} at '{}'",
                    entry.mode, entry.path
                )));
            }
            let path = directory.join(&entry.path);
            if fs::symlink_metadata(&path).is_ok() {
                return Err(invalid(format!(
                    "assembly path collision at '{}'",
                    entry.path
                )));
            }
            let artifact = self.get_artifact(&entry.artifact_id)?;
            let layout = self.load_layout(&artifact.content_hash)?;
            decode_layout_to_file_with_cache(&layout, &self.chunks, &path, &mut decoder)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = if entry.mode == "0755" { 0o755 } else { 0o644 };
                fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
            }
        }
        let link_paths = links.keys().map(String::as_str).collect();
        for (path, bytes) in &links {
            let target = safe_tree_link(path, bytes, &link_paths)?;
            let full_path = directory.join(path);
            fs::create_dir_all(full_path.parent().unwrap())?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(target, full_path)?;
            #[cfg(not(unix))]
            return Err(invalid("symbolic links are unsupported on this platform"));
        }
        Ok(())
    }
}

fn records(inventory: &SyncInventory) -> [(&str, &[Hash]); 3] {
    [
        ("chunk", &inventory.chunks),
        ("layout", &inventory.layouts),
        ("object", &inventory.objects),
    ]
}

fn write_record(
    writer: &mut impl Write,
    checksum: &mut blake3::Hasher,
    bytes: &[u8],
) -> Result<()> {
    if bytes.len() as u64 > MAX_RECORD {
        return Err(invalid("bundle record exceeds the format size limit"));
    }
    let length = (bytes.len() as u64).to_le_bytes();
    checksum.update(&length).update(bytes);
    writer.write_all(&length)?;
    writer.write_all(bytes)?;
    Ok(())
}

fn read_record(reader: &mut impl Read, checksum: &mut blake3::Hasher) -> Result<Vec<u8>> {
    let mut length = [0; 8];
    reader.read_exact(&mut length).map_err(bundle_read_error)?;
    let size = u64::from_le_bytes(length);
    if size > MAX_RECORD {
        return Err(invalid("bundle record exceeds the format size limit"));
    }
    let mut bytes = vec![0; size as usize];
    reader.read_exact(&mut bytes).map_err(bundle_read_error)?;
    checksum.update(&length).update(&bytes);
    Ok(bytes)
}

fn bundle_read_error(error: std::io::Error) -> TalosError {
    if error.kind() == std::io::ErrorKind::UnexpectedEof {
        invalid("truncated bundle")
    } else {
        error.into()
    }
}
