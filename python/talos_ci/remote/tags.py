"""Synchronize immutable releases independently of branch references."""

from talos_ci.remote.hosted import publish_once, select_batch, upload
from talos_ci.remote.protocol import checked_tag
from talos_ci.remote.sync import _spec, open_backend
from talos_ci.remote.transfer import (
    download_revision,
    transfer_pin,
    transfer_report,
)


def push_tags(repo, remote, *, client=None) -> dict:
    spec = _spec(repo, remote)
    repo.check_remote_allowed(spec["url"])
    reports = []
    with open_backend(spec, client) as backend:
        batch = select_batch(backend, write=True)
        if backend is not None:
            if not hasattr(backend, "publish_tag"):
                raise RuntimeError("Remote does not support conditional tag creation.")
            for check in ("ensure_tags", "ensure_conditional_writes"):
                if hasattr(backend, check):
                    getattr(backend, check)()
        for tag in repo.tag_list():
            tag = checked_tag(tag, tag["name"])
            if backend is None:
                reports.append(repo.push_local_remote_tag(remote, tag["name"]))
                continue
            target = tag["target"]
            report = transfer_report("push", remote, tag["name"], target)
            with transfer_pin(repo, target):
                repo._native.validate_snapshot(target, "push-tag")
                inventory = repo.collect_sync_inventory(target)
                upload(repo, backend, batch, inventory, report)
                if batch is None:
                    backend.publish_tag(tag)
                else:
                    publish_once(
                        lambda tag=tag: backend.publish_tag(tag),
                        lambda tag=tag: (backend.get_tag(tag["name"]) or {}).get("target"),
                        f"refs/tags/{tag['name']}",
                        target,
                    )
            reports.append(report)
    return {"direction": "push", "remote": remote, "tags": reports}


def fetch_tags(repo, backend, remote, refs, lazy) -> list[dict]:
    if backend is not None:
        if not hasattr(backend, "get_tag"):
            raise RuntimeError("Remote does not support tag discovery.")
        if hasattr(backend, "ensure_tags"):
            backend.ensure_tags()
    reports = []
    for ref in refs:
        if not ref.startswith("refs/tags/"):
            continue
        name = ref.removeprefix("refs/tags/")
        if backend is None:
            reports.append(repo.fetch_local_remote_tag(remote, name, lazy=lazy))
            continue
        tag = backend.get_tag(name)
        if tag is None:
            raise RuntimeError(f"Remote tag '{name}' disappeared during fetch.")
        tag = checked_tag(tag, name)
        target = tag["target"]
        report = transfer_report("fetch", remote, name, target)
        with transfer_pin(repo, target):
            download_revision(repo, backend, target, lazy, report)
            repo.import_remote_tag(tag)
        reports.append(report)
    return reports
