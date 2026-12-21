use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Extension {
    executable: PathBuf,
    digest: Hash,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    validators: BTreeMap<String, Extension>,
    drivers: BTreeMap<String, Extension>,
}

impl TalosRepo {
    fn policy_path(&self) -> PathBuf {
        self.common_dir.join("approved-extensions-v1.json")
    }

    fn extension_policy(&self) -> Result<Policy> {
        match fs::read(self.policy_path()) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Policy::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn approve_extension(&self, kind: &str, selector: &str, executable: &Path) -> Result<()> {
        let _guard = self.write_lock()?;
        let mut policy = self.extension_policy()?;
        if kind == "driver" {
            globset::Glob::new(selector).map_err(|error| invalid(error.to_string()))?;
        }
        let rules = rules(&mut policy, kind)?;
        if selector.is_empty() {
            return Err(invalid("extension selector cannot be empty"));
        }
        let executable = executable.canonicalize()?;
        if !executable.is_file() {
            return Err(invalid("extension must be a regular executable file"));
        }
        rules.insert(
            selector.to_owned(),
            Extension {
                digest: hash_file(&executable)?,
                executable,
            },
        );
        atomic_write(&self.policy_path(), &serde_json::to_vec_pretty(&policy)?)
    }

    pub fn revoke_extension(&self, kind: &str, selector: &str) -> Result<()> {
        let _guard = self.write_lock()?;
        let mut policy = self.extension_policy()?;
        if rules(&mut policy, kind)?.remove(selector).is_none() {
            return Err(invalid(format!("unknown {kind} '{selector}'")));
        }
        atomic_write(&self.policy_path(), &serde_json::to_vec_pretty(&policy)?)
    }

    pub fn validate_snapshot(&self, rev: &str, phase: &str) -> Result<()> {
        let (id, snapshot) = self.get_snapshot(rev)?;
        self.run_validators(&id, &snapshot, phase)
    }

    pub(in crate::repo) fn run_validators(
        &self,
        id: &Hash,
        snapshot: &Snapshot,
        phase: &str,
    ) -> Result<()> {
        let policy = self.extension_policy()?;
        if policy.validators.is_empty() {
            return Ok(());
        }
        let tree: Tree = self.objects.get(&snapshot.tree_id)?;
        let payload = serde_json::to_vec(&serde_json::json!({
            "protocol": 1, "phase": phase, "id": id, "snapshot": snapshot, "tree": tree,
        }))?;
        for (name, extension) in policy.validators {
            let directory = tempfile::tempdir()?;
            run(&mut extension.command(directory.path())?, &payload)
                .map_err(|e| invalid(format!("validator '{name}' rejected {phase}: {e}")))?;
        }
        Ok(())
    }

    pub(in crate::repo) fn custom_merge(
        &self,
        path: &str,
        base: Option<&[u8]>,
        ours: &[u8],
        theirs: &[u8],
    ) -> Result<Option<Vec<u8>>> {
        let policy = self.extension_policy()?;
        let mut selected = None;
        for (pattern, extension) in &policy.drivers {
            let glob = globset::Glob::new(pattern).map_err(|error| invalid(error.to_string()))?;
            if glob.compile_matcher().is_match(path) && selected.replace(extension).is_some() {
                return Err(invalid(format!(
                    "multiple approved merge drivers match '{path}'"
                )));
            }
        }
        let Some(extension) = selected else {
            return Ok(None);
        };
        let directory = tempfile::tempdir()?;
        for (name, data) in [
            ("base", base.unwrap_or_default()),
            ("ours", ours),
            ("theirs", theirs),
        ] {
            fs::write(directory.path().join(name), data)?;
        }
        let mut command = extension.command(directory.path())?;
        command
            .args(["base", "ours", "theirs"])
            .env("TALOS_PATH", path);
        if base.is_none() {
            command.env("TALOS_BASE_MISSING", "1");
        }
        run(&mut command, &[])
            .map(Some)
            .map_err(|e| invalid(format!("merge driver rejected '{path}': {e}")))
    }
}

fn rules<'a>(policy: &'a mut Policy, kind: &str) -> Result<&'a mut BTreeMap<String, Extension>> {
    match kind {
        "validator" => Ok(&mut policy.validators),
        "driver" => Ok(&mut policy.drivers),
        _ => Err(invalid("extension kind must be validator or driver")),
    }
}

impl Extension {
    fn command(&self, directory: &Path) -> Result<Command> {
        let bytes = fs::read(&self.executable)?;
        if Hash::of_bytes(&bytes) != self.digest {
            return Err(invalid(format!(
                "untrusted extension: {} changed since approval",
                self.executable.display()
            )));
        }
        let copy = directory.join("program");
        fs::write(&copy, bytes)?;
        fs::set_permissions(&copy, fs::metadata(&self.executable)?.permissions())?;
        let mut command = Command::new(copy);
        command.env_clear().current_dir(directory);
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        Ok(command)
    }
}
