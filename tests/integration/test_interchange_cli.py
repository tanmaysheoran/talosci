import getpass
import json
import os
import shlex
import shutil
import socket
import subprocess
import sys
import tarfile
import time
from pathlib import Path

import pytest
from talos_ci import TalosRepository, blake3_hex


def commit(cli, root, message, files=()):
    for path, content in files:
        target = root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(content)
        cli(root, "add", path)
    return json.loads(cli(root, "commit", "-m", message, "--json"))["snapshot_id"]


def log(cli, root):
    return json.loads(cli(root, "log", "--json"))


def run_tool(cwd, *args, **options):
    return subprocess.run(args, cwd=cwd, check=True, capture_output=True, **options).stdout


def test_fsck_reports_missing_objects_and_corrupt_chunks_without_writes(cli, tmp_path):
    cli(tmp_path, "init", ".")
    commit(cli, tmp_path, "alpha", [("a.txt", b"one")])
    commit(cli, tmp_path, "beta", [("b.txt", b"two")])
    control = tmp_path / ".talos"
    assert not json.loads(cli(tmp_path, "fsck", "--json"))["errors"]
    snapshot = log(cli, tmp_path)[-1]
    tree = next((control / "store" / "objects").rglob(f"{snapshot['tree_id']}.json"))
    tree.unlink()
    chunk = next((control / "store" / "chunks").rglob("*.chk"))
    chunk.write_bytes(b"corrupt")

    def metadata():
        return {p.relative_to(control): p.read_bytes() for p in control.rglob("*") if p.is_file()}

    before = metadata()
    report = json.loads(cli(tmp_path, "fsck", "--json", error="errors"))
    assert any(snapshot["tree_id"] in item for item in report["errors"])
    assert any(chunk.stem in item for item in report["errors"])
    assert metadata() == before


@pytest.mark.skipif(not shutil.which("git"), reason="Git executable is required")
def test_git_round_trip_preserves_branches_merge_and_binary(cli, tmp_path):
    source = tmp_path / "git"
    source.mkdir()
    run_tool(source, "git", "init", "-b", "main")
    run_tool(source, "git", "config", "user.name", "Engineer")
    run_tool(source, "git", "config", "user.email", "eng@example.org")
    payload = bytes(range(256)) * 13
    (source / "model.blob").write_bytes(payload)
    run_tool(source, "git", "add", ".")
    run_tool(source, "git", "commit", "-m", "base")
    run_tool(source, "git", "switch", "-c", "topic")
    (source / "topic.txt").write_bytes(b"topic\r\n")
    run_tool(source, "git", "add", ".")
    run_tool(source, "git", "commit", "-m", "topic")
    run_tool(source, "git", "switch", "main")
    (source / "script.sh").write_bytes(b"#!/bin/sh\nexit 0\n")
    (source / "script.sh").chmod(0o755)
    (source / "helpers").mkdir()
    (source / "helpers" / "run").symlink_to("../script.sh")
    run_tool(source, "git", "add", ".")
    run_tool(source, "git", "commit", "-m", "main")
    run_tool(source, "git", "merge", "--no-ff", "topic", "-m", "merge")
    run_tool(source, "git", "tag", "-a", "v1", "-m", "Release")
    native = tmp_path / "talos"
    imported = json.loads(cli(tmp_path, "git", "import", source, native))
    assert set(imported["refs"]) == {"refs/heads/main", "refs/heads/topic", "refs/tags/v1"}
    assert imported["losses"] and all("helpers/run" not in item for item in imported["losses"])
    assert (native / "model.blob").read_bytes() == payload
    assert (native / "script.sh").stat().st_mode & 0o111
    assert os.readlink(native / "helpers" / "run") == "../script.sh"
    exported = tmp_path / "export.git"
    result = json.loads(cli(native, "git", "export", exported))
    assert len(result["commits"]) == 4 and result["losses"]
    assert run_tool(source, "git", "rev-parse", "main^{tree}") == run_tool(
        exported, "git", "rev-parse", "main^{tree}"
    )
    assert len(run_tool(exported, "git", "show", "-s", "--format=%P", "main").split()) == 2
    assert run_tool(exported, "git", "show", "topic:topic.txt") == b"topic\r\n"
    assert run_tool(exported, "git", "show", "main:model.blob") == payload
    assert run_tool(exported, "git", "show", "main:helpers/run") == b"../script.sh"
    assert run_tool(exported, "git", "ls-tree", "main", "helpers/run").startswith(b"120000 blob ")
    archive = tmp_path / "linked.tar"
    cli(native, "archive", "HEAD", archive)
    with tarfile.open(archive) as tar:
        assert tar.getmember("./helpers/run").linkname == "../script.sh"


@pytest.mark.skipif(not shutil.which("git"), reason="Git executable is required")
def test_git_interchange_rejects_escaping_links_without_publishing(cli, tmp_path):
    source, native, exported = (tmp_path / path for path in ("source", "talos", "export.git"))
    run_tool(tmp_path, "git", "init", "-b", "main", str(source))
    (source / "README").write_text("model\n")
    (source / "alias").symlink_to("README")
    run_tool(source, "git", "add", ".")
    run_tool(
        source,
        "git",
        "-c",
        "user.name=Engineer",
        "-c",
        "user.email=eng@example.org",
        "commit",
        "-m",
        "initial",
    )
    cli(tmp_path, "git", "import", source, native)

    (source / "alias").unlink()
    (source / "alias").symlink_to("../outside")
    run_tool(source, "git", "add", "alias")
    run_tool(
        source,
        "git",
        "-c",
        "user.name=Engineer",
        "-c",
        "user.email=eng@example.org",
        "commit",
        "-m",
        "escaping link",
    )
    rejected = tmp_path / "rejected"
    cli(tmp_path, "git", "import", source, rejected, error="unsafe symbolic link target")
    assert not rejected.exists()

    repo = TalosRepository.open(native)
    tree = repo.snapshot_tree("HEAD")
    alias = next(entry for entry in tree["entries"] if entry["path"] == "alias")
    alias["artifact_id"] = repo.ingest_bytes("target.txt", b"../outside")["artifact_id"]

    def store(record):
        raw = json.dumps(record, separators=(",", ":")).encode()
        identity = blake3_hex(raw)
        repo.import_raw_blob("object", identity, raw)
        return identity

    snapshot = repo.get_snapshot("HEAD")["snapshot"]
    snapshot["tree_id"] = store(tree)
    bad_tip = store(snapshot)
    repo.index_imported_snapshot(bad_tip)
    repo.set_branch_ref("bad", bad_tip)
    cli(native, "git", "export", exported, error="unsafe symbolic link target")
    assert not exported.exists()


@pytest.mark.skipif(not shutil.which("git"), reason="Git executable is required")
def test_git_import_refuses_shallow_source_before_creating_destination(cli, tmp_path):
    origin = tmp_path / "origin"
    shallow = tmp_path / "shallow"
    dest = tmp_path / "talos"
    run_tool(tmp_path, "git", "init", "-b", "main", str(origin))
    for message in ("first", "second"):
        run_tool(
            origin,
            "git",
            "-c",
            "user.name=Engineer",
            "-c",
            "user.email=eng@example.org",
            "commit",
            "--allow-empty",
            "-m",
            message,
        )
    run_tool(tmp_path, "git", "clone", "--depth", "1", origin.as_uri(), str(shallow))
    cli(tmp_path, "git", "import", shallow, dest, error="git fetch --unshallow")
    assert not dest.exists()
    run_tool(shallow, "git", "fetch", "--unshallow")
    report = json.loads(cli(tmp_path, "git", "import", shallow, dest))
    assert len(report["commits"]) == 2


def test_patch_crlf_and_no_final_newline_and_stale_context(cli, tmp_path):
    cli(tmp_path, "init", ".")
    old = commit(cli, tmp_path, "before", [("note.txt", b"one\r\ntwo")])
    new = commit(cli, tmp_path, "after", [("note.txt", b"one\r\nTWO\r\nthree"), ("empty", b"")])
    patch = tmp_path.parent / f"{tmp_path.name}.json"
    cli(tmp_path, "patch", "export", old, new, patch)
    cli(tmp_path, "checkout", old)
    note = tmp_path / "note.txt"
    note.write_bytes(b"changed\r\ntwo")
    cli(tmp_path, "patch", "apply", patch, error="stale patch context")
    assert note.read_bytes() == b"changed\r\ntwo"
    assert not (tmp_path / "empty").exists()
    note.write_bytes(b"one\r\ntwo")
    cli(tmp_path, "patch", "apply", patch)
    assert note.read_bytes() == b"one\r\nTWO\r\nthree"
    assert (tmp_path / "empty").read_bytes() == b""
    cli(tmp_path, "patch", "apply", patch, error="stale patch context")


def test_validators_and_drivers_require_unchanged_local_approval(cli, tmp_path):
    root = tmp_path / "repo"
    cli(tmp_path, "init", root)
    seed = commit(cli, root, "base", [("policy.txt", b"base\n")])
    validator = tmp_path / "validator"
    validator.write_text("#!/bin/sh\nexit 9\n")
    validator.chmod(0o700)
    cli(root, "extension", "approve", "validator", "gate", validator)
    (root / "policy.txt").write_bytes(b"ours\n")
    cli(root, "add", "policy.txt")
    cli(root, "commit", "-m", "blocked", error="validator 'gate' rejected")
    assert log(cli, root)[0]["id"] == seed
    validator.write_text("#!/bin/sh\nexit 0\n")
    cli(root, "commit", "-m", "blocked", error="untrusted extension")
    cli(root, "extension", "approve", "validator", "gate", validator)
    ours = commit(cli, root, "ours")
    cli(root, "branch", "topic", seed)
    cli(root, "checkout", "topic")
    commit(cli, root, "theirs", [("policy.txt", b"theirs\n")])
    cli(root, "checkout", "main")
    driver = tmp_path / "driver"
    driver.write_text("#!/bin/sh\nexit 3\n")
    driver.chmod(0o700)
    cli(root, "extension", "approve", "driver", "policy.txt", driver)
    cli(root, "merge", "topic", error="merge driver rejected")
    assert log(cli, root)[0]["id"] == ours
    assert (root / "policy.txt").read_bytes() == b"ours\n"
    driver.write_text('#!/bin/sh\ncat "$3"\n')
    cli(root, "merge", "topic", error="untrusted extension")
    cli(root, "extension", "approve", "driver", "policy.txt", driver)
    cli(root, "merge", "topic")
    assert (root / "policy.txt").read_bytes() == b"theirs\n"
    assert len(log(cli, root)[0]["parents"]) == 2


@pytest.mark.skipif(not shutil.which("ssh-keygen"), reason="OpenSSH is required")
def test_signed_release_bundle_is_portable_and_untrusted_until_approved(cli, tmp_path):
    root = tmp_path / "source"
    cli(tmp_path, "init", root)
    target = commit(cli, root, "release", [("assembly.bin", bytes(range(256)))])
    cli(root, "tag", "-a", "-m", "Release", "v1")
    key = tmp_path / "key"
    run_tool(tmp_path, "ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(key))
    record = tmp_path / "release.json"
    record.write_text(cli(root, "signature", "sign", "tag", "v1", "release@example.org", key))
    cli(root, "signature", "sign", "snapshot", target, "release@example.org", key)
    cli(root, "signature", "verify", "tag", "v1", error="untrusted signing key")
    cli(root, "signature", "trust", "release@example.org", key.with_suffix(".pub"))
    cli(root, "signature", "verify", "tag", "v1", "--record", record)
    edited = json.loads(record.read_text())
    edited["principal"] = "other@example.org"
    record.write_text(json.dumps(edited))
    cli(root, "signature", "verify", "tag", "v1", "--record", record, error="tampered")
    cli(root, "signature", "verify", "snapshot", target)
    bundle = tmp_path / "release.tlb"
    archive = tmp_path / "release.tar"
    cli(root, "bundle", "create", "v1", bundle)
    cli(root, "archive", "v1", archive)
    with tarfile.open(archive) as tar:
        assert tar.extractfile("./assembly.bin").read() == bytes(range(256))
    cli(root, "bundle", "verify", bundle)
    truncated = tmp_path / "truncated.tlb"
    truncated.write_bytes(bundle.read_bytes()[:-12])
    broken = tmp_path / "broken"
    cli(root, "bundle", "restore", truncated, broken, error="truncated bundle")
    assert not broken.exists()
    restored = tmp_path / "restored"
    cli(tmp_path, "bundle", "restore", bundle, restored)
    assert (restored / "assembly.bin").read_bytes() == bytes(range(256))
    assert log(cli, restored)[0]["id"] == target
    assert "offline = true" in (restored / ".talos" / "config.toml").read_text()
    cli(restored, "signature", "verify", "tag", "v1", error="untrusted signing key")
    cli(restored, "signature", "trust", "release@example.org", key.with_suffix(".pub"))
    cli(restored, "signature", "verify", "tag", "v1")


def test_submodules_restore_nested_pins_and_reject_cycle(cli, tmp_path):
    roots = [tmp_path / name for name in ("assembly", "module", "part")]
    for root in roots:
        cli(tmp_path, "init", root)
        commit(cli, root, "base", [("identity", root.name.encode())])
    assembly, module, part = roots
    cli(module, "submodule", "pin", "child", "part", part)
    commit(cli, module, "nested")
    cli(assembly, "submodule", "pin", "module", "module", module)
    commit(cli, assembly, "assembly")
    commit(cli, part, "change the source after pinning", [("identity", b"changed")])
    restored = tmp_path / "ready"
    cli(
        assembly,
        "submodule",
        "restore",
        restored,
        "--source",
        f"module={module}",
        "--source",
        f"part={part}",
    )
    assert (restored / "module" / "child" / "identity").read_bytes() == b"part"
    cli(module, "submodule", "pin", "outer", "assembly", assembly)
    commit(cli, module, "create an indirect repository cycle")
    cli(assembly, "submodule", "pin", "module", "module", module)
    commit(cli, assembly, "adopt recursive component")
    rejected = tmp_path / "rejected"
    cli(
        assembly,
        "submodule",
        "restore",
        rejected,
        "--source",
        f"module={module}",
        "--source",
        f"part={part}",
        "--source",
        f"assembly={assembly}",
        error="dependency cycle",
    )
    assert not rejected.exists()


def test_shallow_blobless_clone_deepens_and_hydrates(cli, tmp_path):
    root, remote, cloned = (tmp_path / path for path in ("source", "cas", "clone"))
    cli(tmp_path, "init", root)
    ids = [commit(cli, root, str(i), [("model.txt", bytes([65 + i]) * 5000)]) for i in range(4)]
    cli(root, "remote", "add", "origin", remote)
    cli(root, "push")
    report = json.loads(
        cli(tmp_path, "clone", remote, cloned, "--depth", 1, "--filter", "blob:none", "--json")
    )
    assert report["chunks_transferred"] == 0 and report["snapshot_id"] == ids[-1]
    assert [item["id"] for item in log(cli, cloned)] == ids[-1:]
    assert not (cloned / "model.txt").exists()
    check = json.loads(cli(cloned, "fsck", "--json"))
    assert not check["errors"] and check["deferred"]
    cli(cloned, "hydrate", "model.txt")
    assert (cloned / "model.txt").read_bytes() == b"D" * 5000
    cli(cloned, "fetch", "--deepen", 1)
    assert [item["id"] for item in log(cli, cloned)] == list(reversed(ids[-2:]))
    cli(cloned, "fetch", "--unshallow")
    assert [item["id"] for item in log(cli, cloned)] == list(reversed(ids))


@pytest.fixture
def ssh_remote(tmp_path, monkeypatch):
    ssh = shutil.which("ssh")
    sshd = shutil.which("sshd") or ("/usr/sbin/sshd" if Path("/usr/sbin/sshd").exists() else None)
    if not (ssh and sshd and shutil.which("ssh-keygen")):
        pytest.skip("OpenSSH client and server are required")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    for filename in ("host", "client"):
        run_tool(
            tmp_path, "ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(tmp_path / filename)
        )
    known_hosts = tmp_path / "known_hosts"
    known_hosts.write_text(f"[127.0.0.1]:{port} {(tmp_path / 'host.pub').read_text()}")
    client_conf = tmp_path / "ssh_config"
    client_conf.write_text(
        f"IdentityFile {tmp_path / 'client'}\n"
        f"UserKnownHostsFile {known_hosts}\n"
        "IdentitiesOnly yes\nConnectTimeout 2\n"
    )
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    wrapper = bin_dir / "ssh"
    wrapper.write_text(
        f'#!/bin/sh\nexec {shlex.quote(ssh)} -F {shlex.quote(str(client_conf))} "$@"\n'
    )
    wrapper.chmod(0o700)
    monkeypatch.setenv("PATH", f"{bin_dir}:{os.environ['PATH']}")
    server_conf = tmp_path / "sshd_config"
    server_conf.write_text(
        f"ListenAddress 127.0.0.1\nPort {port}\nHostKey {tmp_path / 'host'}\n"
        f"PidFile {tmp_path / 'pid'}\nAuthorizedKeysFile {tmp_path / 'client.pub'}\n"
        f"SetEnv PATH={Path(sys.executable).parent}:/usr/bin:/bin\n"
        "StrictModes no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n"
        "PermitRootLogin prohibit-password\n"
        "LogLevel ERROR\n"
    )
    remote = tmp_path / "remote's storage"
    user = getpass.getuser()
    log_file = tmp_path / "sshd.log"
    with (
        log_file.open("wb") as errors,
        subprocess.Popen([sshd, "-D", "-e", "-f", str(server_conf)], stderr=errors) as daemon,
    ):
        try:
            for _ in range(100):
                if daemon.poll() is not None:
                    pytest.skip(f"Cannot run local sshd: {log_file.read_text().strip()}")
                try:
                    with socket.create_connection(("127.0.0.1", port), timeout=0.05):
                        break
                except OSError:
                    time.sleep(0.02)
            else:
                pytest.skip("Local sshd did not start")
            attempt = subprocess.run(
                [str(wrapper), "-p", str(port), f"{user}@127.0.0.1", "true"],
                check=False,
                capture_output=True,
            )
            if attempt.returncode:
                pytest.skip(f"Local sshd cannot authenticate: {attempt.stderr.decode().strip()}")
            yield f"ssh://{user}@127.0.0.1:{port}{remote}"
        finally:
            daemon.terminate()


def test_ssh_resolves_fetches_publishes_and_rejects_stale_lease(cli, tmp_path, ssh_remote):
    root = tmp_path / "origin"
    cli(tmp_path, "init", root)
    initial = commit(cli, root, "base", [("note.txt", b"base")])
    cli(root, "remote", "add", "origin", ssh_remote)
    cli(root, "push")
    cli(root, "branch", "review")
    cli(root, "push", "origin", "review")
    assert json.loads(cli(root, "remote", "refs", "origin"))["refs/heads/review"] == initial
    peer = tmp_path / "peer"
    cli(tmp_path, "clone", ssh_remote, peer, "--branch", "review")
    assert (peer / "note.txt").read_bytes() == b"base"
    cli(root, "checkout", "review")
    new = commit(cli, root, "review update", [("note.txt", b"published")])
    cli(root, "push", "origin", "review")
    cli(
        peer,
        "push",
        "origin",
        "review",
        f"--force-with-lease=review:{initial}",
        error="stale lease",
    )
    assert json.loads(cli(peer, "remote", "refs", "origin"))["refs/heads/review"] == new
    cli(peer, "fetch", "origin", "review")
    assert (peer / "note.txt").read_bytes() == b"base"
    cli(peer, "pull", "origin", "review")
    assert (peer / "note.txt").read_bytes() == b"published"
