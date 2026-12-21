use super::*;

const NAMESPACE: &str = "talos-release-v1";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignatureRecord {
    version: u32,
    principal: String,
    payload: serde_json::Value,
    signature: String,
}

fn keygen() -> Command {
    Command::new("ssh-keygen")
}

fn valid_principal(principal: &str) -> Result<()> {
    if principal.is_empty()
        || !principal
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"@._+-".contains(&byte))
    {
        return Err(invalid("invalid signing principal"));
    }
    Ok(())
}

impl TalosRepo {
    fn signature_subject(&self, kind: &str, name: &str) -> Result<(String, serde_json::Value)> {
        match kind {
            "snapshot" => {
                let id = self.resolve_rev(name)?;
                Ok((
                    id.to_hex(),
                    serde_json::json!({"kind": kind, "snapshot": id}),
                ))
            }
            "tag" => {
                let tag = self
                    .tag_list()?
                    .into_iter()
                    .find(|tag| tag.name == name)
                    .ok_or_else(|| TalosError::RefNotFound(name.into()))?;
                Ok((name.into(), serde_json::json!({"kind": kind, "tag": tag})))
            }
            _ => Err(invalid("signing subject must be snapshot or tag")),
        }
    }

    fn signature_path(&self, kind: &str, subject: &str) -> PathBuf {
        self.common_dir
            .join("signatures-v1")
            .join(kind)
            .join(Hash::of_bytes(subject.as_bytes()).to_hex())
    }

    fn trust_path(&self) -> PathBuf {
        self.common_dir.join("allowed-signers-v1")
    }

    pub fn trust_signer(&self, principal: &str, public_key: &Path) -> Result<()> {
        valid_principal(principal)?;
        let _guard = self.write_lock()?;
        let key = fs::read_to_string(public_key)?;
        let mut fields = key.split_ascii_whitespace();
        let (Some(algorithm), Some(encoded)) = (fields.next(), fields.next()) else {
            return Err(invalid("expected an OpenSSH public key"));
        };
        if !algorithm.starts_with("ssh-")
            && !algorithm.starts_with("ecdsa-")
            && !algorithm.starts_with("sk-")
        {
            return Err(invalid("expected an OpenSSH public key"));
        }
        if !encoded
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
            || key.trim().contains('\n')
        {
            return Err(invalid("invalid OpenSSH public key"));
        }
        run(keygen().args(["-l", "-f"]).arg(public_key), &[])?;
        let path = self.trust_path();
        let mut trust = match fs::read_to_string(&path) {
            Ok(value) => value,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error.into()),
        };
        let line = format!("{principal} {algorithm} {encoded}");
        if !trust.lines().any(|existing| existing == line) {
            trust.push_str(&line);
            trust.push('\n');
            atomic_write(&path, trust.as_bytes())?;
        }
        Ok(())
    }

    pub fn untrust_signer(&self, principal: &str) -> Result<()> {
        valid_principal(principal)?;
        let _guard = self.write_lock()?;
        let path = self.trust_path();
        let existing = fs::read_to_string(&path)?;
        let trust: String = existing
            .lines()
            .filter(|line| line.split_ascii_whitespace().next() != Some(principal))
            .map(|line| format!("{line}\n"))
            .collect();
        atomic_write(&path, trust.as_bytes())
    }

    pub fn sign_release(
        &self,
        kind: &str,
        name: &str,
        principal: &str,
        key: &Path,
    ) -> Result<SignatureRecord> {
        valid_principal(principal)?;
        let _guard = self.write_lock()?;
        let (subject, payload) = self.signature_subject(kind, name)?;
        let message = signing_message(principal, &payload)?;
        let output = run(
            keygen()
                .args(["-Y", "sign", "-n", NAMESPACE, "-f"])
                .arg(key),
            &message,
        )?;
        let record = SignatureRecord {
            version: 1,
            principal: principal.into(),
            payload,
            signature: String::from_utf8(output)
                .map_err(|_| invalid("invalid OpenSSH signature output"))?,
        };
        atomic_write(
            &self.signature_path(kind, &subject),
            &serde_json::to_vec_pretty(&record)?,
        )?;
        Ok(record)
    }

    pub fn verify_release(
        &self,
        kind: &str,
        name: &str,
        external: Option<&Path>,
    ) -> Result<String> {
        let (subject, expected) = self.signature_subject(kind, name)?;
        let path = self.signature_path(kind, &subject);
        let path = external.unwrap_or(&path);
        let record: SignatureRecord = serde_json::from_slice(&fs::read(path)?)
            .map_err(|error| invalid(format!("tampered signature record: {error}")))?;
        if record.version != 1 || record.payload != expected {
            return Err(invalid(
                "tampered signature record or mismatched release subject",
            ));
        }
        valid_principal(&record.principal)?;
        let temp = tempfile::NamedTempFile::new()?;
        fs::write(temp.path(), &record.signature)?;
        let message = signing_message(&record.principal, &record.payload)?;
        if !captured(
            keygen()
                .args(["-Y", "check-novalidate", "-n", NAMESPACE, "-s"])
                .arg(temp.path()),
            &message,
        )?
        .status
        .success()
        {
            return Err(invalid(
                "tampered signature: cryptographic verification failed",
            ));
        }
        let trust = self.trust_path();
        if !trust.is_file()
            || !captured(
                keygen()
                    .args([
                        "-Y",
                        "verify",
                        "-n",
                        NAMESPACE,
                        "-I",
                        &record.principal,
                        "-f",
                    ])
                    .arg(trust)
                    .arg("-s")
                    .arg(temp.path()),
                &message,
            )?
            .status
            .success()
        {
            return Err(invalid(format!(
                "untrusted signing key for '{}'",
                record.principal
            )));
        }
        Ok(record.principal)
    }

    pub(super) fn release_signature(
        &self,
        kind: &str,
        subject: &str,
    ) -> Result<Option<SignatureRecord>> {
        match fs::read(self.signature_path(kind, subject)) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn store_signature(
        &self,
        kind: &str,
        subject: &str,
        record: &SignatureRecord,
    ) -> Result<()> {
        atomic_write(
            &self.signature_path(kind, subject),
            &serde_json::to_vec_pretty(record)?,
        )
    }
}

fn signing_message(principal: &str, payload: &serde_json::Value) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&serde_json::json!({
        "version": 1, "principal": principal, "release": payload,
    }))?)
}
