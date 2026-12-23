from __future__ import annotations

import json
import sys
from pathlib import Path

import typer

from talos_ci._native import NativeRepo, serve_ssh

from .application import _emit_json, _open_repo, app, remote_app

git_app = typer.Typer(help="Convert local Git and Talos histories.", no_args_is_help=True)
bundle_app = typer.Typer(
    help="Create, verify, or restore offline release bundles.", no_args_is_help=True
)
patch_app = typer.Typer(help="Exchange byte-exact text patches.", no_args_is_help=True)
extension_app = typer.Typer(
    help="Manage locally approved validators and merge drivers.", no_args_is_help=True
)
signature_app = typer.Typer(
    help="Sign and verify release subjects with OpenSSH keys.", no_args_is_help=True
)
submodule_app = typer.Typer(
    help="Pin and restore nested repository assemblies.", no_args_is_help=True
)

app.add_typer(git_app, name="git")
app.add_typer(bundle_app, name="bundle")
app.add_typer(patch_app, name="patch")
app.add_typer(extension_app, name="extension")
app.add_typer(signature_app, name="signature")
app.add_typer(submodule_app, name="submodule")


@app.command()
def fsck(
    repo: Path = typer.Option(Path("."), "--repo", help="Repository to check."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Check stored objects, layouts, chunks and graph connectivity without recovery or writes.

    The report covers what is present now. It does not sync files to disk.

    Temporary space must be outside the checked and main worktrees.
    On Unix, set TMPDIR to use a larger filesystem for mesh reconstruction.
    """
    report = json.loads(NativeRepo.fsck_json(str(repo)))
    if as_json:
        _emit_json(report)
    else:
        typer.echo(
            f"Checked {report['objects']} objects, {report['layouts']} layouts, "
            f"{report['chunks']} chunks; {len(report['deferred'])} deferred."
        )
        for error in report["errors"]:
            typer.echo(error, err=True)
    if report["errors"]:
        raise typer.Exit(1)


@git_app.command("import")
def git_import(source: Path, destination: Path) -> None:
    """Convert local Git history and files, including safe symlinks, to a new Talos repository."""
    _emit_json(json.loads(NativeRepo.git_import_json(str(source), str(destination))))


@git_app.command("export")
def git_export(destination: Path) -> None:
    """Export local branches and tags to a new bare Git repository and print a loss report."""
    _emit_json(json.loads(_open_repo()._native.git_export_json(str(destination))))


@remote_app.command("refs")
def remote_refs(remote: str) -> None:
    """Resolve advertised refs on a named filesystem or SSH remote."""
    _emit_json(_open_repo().list_local_remote_refs(remote))


@remote_app.command("ssh-serve", hidden=True)
def ssh_serve(root: Path) -> None:
    """Serve one binary CAS request over OpenSSH."""
    sys.stdout.buffer.write(serve_ssh(str(root), sys.stdin.buffer.read()))


@app.command()
def archive(rev: str, output: Path) -> None:
    """Write a tar archive of the selected snapshot's files."""
    typer.echo(_open_repo()._native.archive_snapshot(rev, str(output)))


@bundle_app.command("create")
def bundle_create(rev: str, output: Path) -> None:
    """Save the selected release's full parent, object, layout and chunk closure."""
    typer.echo(_open_repo()._native.create_bundle(rev, str(output)))


@bundle_app.command("verify")
def bundle_verify(bundle: Path) -> None:
    """Check the complete bundle, including checksum and referenced content."""
    typer.echo(NativeRepo.verify_bundle(str(bundle)))


@bundle_app.command("restore")
def bundle_restore(bundle: Path, destination: Path) -> None:
    """Validate and restore a bundle into a new offline Talos repository."""
    typer.echo(NativeRepo.restore_bundle(str(bundle), str(destination)))


@patch_app.command("export")
def patch_export(base: str, target: str, output: Path) -> None:
    """Export a versioned text exchange patch between two revisions."""
    count = _open_repo()._native.export_patch(base, target, str(output))
    typer.echo(f"Exported {count} paths.")


@patch_app.command("apply")
def patch_apply(patch: Path) -> None:
    """Apply and stage a patch after verifying each path's exact base bytes."""
    _emit_json(_open_repo()._native.apply_patch(str(patch)))


@extension_app.command("approve")
def extension_approve(kind: str, selector: str, executable: Path) -> None:
    """Approve a validator NAME or driver GLOB by hashing the local executable."""
    _open_repo()._native.approve_extension(kind, selector, str(executable))


@extension_app.command("revoke")
def extension_revoke(kind: str, selector: str) -> None:
    """Remove a local validator or merge driver approval."""
    _open_repo()._native.revoke_extension(kind, selector)


@signature_app.command("trust")
def signature_trust(principal: str, public_key: Path) -> None:
    """Add a public OpenSSH key to this repository's local trust store."""
    _open_repo()._native.trust_signer(principal, str(public_key))


@signature_app.command("untrust")
def signature_untrust(principal: str) -> None:
    """Revoke all locally trusted keys for a signing principal."""
    _open_repo()._native.untrust_signer(principal)


@signature_app.command("sign")
def signature_sign(kind: str, name: str, principal: str, key: Path) -> None:
    """Sign a snapshot revision or tag and emit a portable detached record."""
    _emit_json(json.loads(_open_repo()._native.sign_release_json(kind, name, principal, str(key))))


@signature_app.command("verify")
def signature_verify(
    kind: str,
    name: str,
    record: Path | None = typer.Option(
        None, "--record", help="Verify an external detached record."
    ),
) -> None:
    """Verify a release against the locally trusted signer keys."""
    principal = _open_repo()._native.verify_release(kind, name, str(record) if record else None)
    typer.echo(f"Verified: {principal}")


@submodule_app.command("pin")
def submodule_pin(path: str, source: str, repository: Path, rev: str = "HEAD") -> None:
    """Record and stage a component's exact snapshot ID at a mount path."""
    typer.echo(_open_repo()._native.pin_submodule(path, source, str(repository), rev))


@submodule_app.command("list")
def submodule_list(rev: str = "HEAD") -> None:
    """List a revision's component aliases, mount paths and snapshot IDs."""
    _emit_json(json.loads(_open_repo()._native.list_submodules_json(rev)))


@submodule_app.command("restore")
def submodule_restore(
    destination: Path,
    rev: str = typer.Option("HEAD", "--rev"),
    source: list[str] = typer.Option([], "--source", help="Local source mapping NAME=REPOSITORY."),
) -> None:
    """Materialize a snapshot and all pinned components into a new directory."""
    sources = {}
    for mapping in source:
        name, sep, path = mapping.partition("=")
        if not sep or not path or name in sources:
            raise typer.BadParameter("expected distinct --source NAME=REPOSITORY mappings")
        sources[name] = path
    _emit_json(_open_repo()._native.restore_submodules(rev, str(destination), sources))
