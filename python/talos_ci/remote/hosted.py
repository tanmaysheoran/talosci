from __future__ import annotations

import os

from talos_ci.remote.http import HttpRemoteBackend, RemoteHttpError
from talos_ci.remote.protocol import checked_ref


def select_batch(backend, *, write=False, subset=False):
    if type(backend) is not HttpRemoteBackend:
        if subset:
            raise ValueError("Selected hosted history requires a built-in Talos HTTP remote.")
        return None

    mode = os.environ.get("TALOS_TRANSFER_MODE", "legacy")
    if mode not in {"legacy", "auto", "batch"}:
        raise ValueError("TALOS_TRANSFER_MODE must be legacy, auto or batch.")
    if mode == "legacy":
        if subset:
            raise ValueError("Hosted subsets require TALOS_TRANSFER_MODE=auto or batch.")
        return None

    from talos_ci.remote.batch_http import BatchUnavailable

    required = mode == "batch" or subset
    batch = backend.batch(required=required)
    if batch is None:
        return None
    caps = batch.capabilities
    if caps.probe and caps.read and (caps.write or not write) and (caps.subset or not subset):
        return batch
    if required:
        need = "probe and read"
        if write:
            need = "probe, read and write"
        if subset:
            need += " with subset-v1"
        raise BatchUnavailable(f"Talos server does not support batch {need}.")
    return None


def upload(repo, backend, batch, inventory, report):
    if batch is None:
        from talos_ci.remote.transfer import upload_inventory

        upload_inventory(repo, backend, inventory, report)
    else:
        from talos_ci.remote.send import send_inventory

        send_inventory(repo, batch, inventory, report, backend=backend)


def publish_once(publish, observe, label, target):
    try:
        publish()
    except (RuntimeError, ValueError, OSError) as exc:
        if (
            isinstance(exc, RemoteHttpError)
            and 400 <= exc.status_code < 500
            and exc.status_code not in (408, 422)
        ):
            raise
        try:
            current = observe()
            state = f"observed {current}" if current else "observed no target"
        except (RuntimeError, ValueError, OSError, KeyError, TypeError):
            state = "could not read back the target"
        raise RuntimeError(
            f"Publication of {label} at {target} is uncertain; {state}. "
            "Fetch to reconcile before pushing again."
        ) from exc


def clone_history(batch, spec, destination, branch, *, lazy=False, selection=None):
    from talos_ci._native import NativeRepo
    from talos_ci.remote.receive import receive_branch
    from talos_ci.vcs import TalosRepository

    info = batch.metadata
    chosen = branch or info.get("default_branch") or "main"
    ref = checked_ref(f"refs/heads/{chosen}")
    heads = {
        name: target
        for name, target in HttpRemoteBackend.metadata_refs(info).items()
        if name.startswith("refs/heads/")
    }
    if ref not in heads:
        raise ValueError(f"Remote ref not found: origin/{chosen}")
    target = heads.pop(ref)
    pending, root = NativeRepo._prepare_clone(destination)
    try:
        repo = TalosRepository.init(root, offline=False)
        (repo.root / ".talosignore").unlink()
        repo.remote_add(
            "origin", spec["url"], endpoint=spec.get("endpoint"), region=spec.get("region")
        )
        policy = selection or {"mode": "full", "lazy": lazy}

        def receive(current, name, tip):
            return receive_branch(
                current,
                batch,
                {
                    "remote": "origin",
                    "branch": name,
                    "expected": None,
                    "target": tip,
                    "selection": policy,
                },
            )

        report = receive(repo, chosen, target)
        if selection is None:
            for other, tip in heads.items():
                receive(repo, other.removeprefix("refs/heads/"), tip)
        repo.integrate_fast_forward(chosen, target, lazy=lazy)
        if chosen != "main":
            repo.checkout(chosen, lazy=lazy)
        if selection is not None:
            repo.branch_set_upstream(chosen, "origin", chosen)
        else:
            report["direction"] = "pull"
        del repo
        pending.publish()
    finally:
        pending.cancel()
    return TalosRepository.open(destination), report
