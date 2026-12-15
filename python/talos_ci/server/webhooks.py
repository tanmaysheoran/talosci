"""Outbound Discord, Slack, and HMAC-signed JSON webhook dispatcher."""

from __future__ import annotations

import asyncio
import hashlib
import hmac
import ipaddress
import json
import logging
from pathlib import Path
from typing import Any
from urllib.parse import urlsplit

import httpx

from talos_ci.server.collab_store import CollabStore

logger = logging.getLogger(__name__)

WEBHOOK_EVENTS = frozenset(
    {"run.completed", "run.failed", "pr.opened", "pr.reviewed", "pr.merged", "ping"}
)

# Block cloud instance metadata / link-local endpoints to prevent SSRF
_BLOCKED_HOSTS = frozenset({"169.254.169.254", "metadata.google.internal", "metadata"})


def validate_webhook_url(url: str) -> str:
    clean = url.strip()
    parts = urlsplit(clean)
    if parts.scheme not in {"http", "https"} or not parts.hostname:
        raise ValueError("Webhook URL must be a valid http:// or https:// URL.")
    host = parts.hostname.lower()
    if host in _BLOCKED_HOSTS:
        raise ValueError("Webhook target host is not permitted.")
    try:
        ip = ipaddress.ip_address(host)
        if ip.is_link_local or ip.is_multicast:
            raise ValueError("Webhook target IP address is not permitted.")
    except ValueError as exc:
        if "not permitted" in str(exc):
            raise
    return clean


def format_webhook_payload(
    provider: str,
    repo: str,
    event: str,
    payload: dict[str, Any],
) -> dict[str, Any]:
    """Build provider-native payload for Generic JSON, Discord embeds, or Slack blocks."""
    summary = str(payload.get("summary") or f"[{repo}] {event}")
    if provider == "discord":
        color = 0x16A34A if event in {"run.completed", "pr.merged"} else (
            0xDC2626 if event == "run.failed" else 0x2563EB
        )
        fields = [
            {"name": str(k), "value": str(v)[:256], "inline": True}
            for k, v in (payload.get("fields") or {}).items()
        ][:8]
        return {
            "username": "TalosCI",
            "embeds": [
                {
                    "title": f"{repo} · {event}",
                    "description": summary[:1000],
                    "color": color,
                    "fields": fields,
                }
            ],
        }
    if provider == "slack":
        field_lines = [
            f"*{k}*: {v}" for k, v in (payload.get("fields") or {}).items()
        ][:8]
        text = f"*{repo} · `{event}`*\n{summary}"
        if field_lines:
            text += "\n" + " · ".join(field_lines)
        return {
            "text": f"[{repo}] {event}: {summary}",
            "blocks": [{"type": "section", "text": {"type": "mrkdwn", "text": text}}],
        }
    return {
        "event": event,
        "repo": repo,
        "payload": payload,
    }


async def deliver_single_webhook(
    store: CollabStore,
    hook: dict[str, Any],
    repo: str,
    event: str,
    payload: dict[str, Any],
) -> dict[str, Any]:
    body_obj = format_webhook_payload(hook["provider"], repo, event, payload)
    body_bytes = json.dumps(body_obj, separators=(",", ":")).encode("utf-8")
    headers = {
        "Content-Type": "application/json",
        "User-Agent": "TalosCI-Webhook/0.1",
        "X-Talos-Event": event,
        "X-Talos-Delivery": hook["id"],
    }
    secret = str(hook.get("secret") or "")
    if secret:
        sig = hmac.new(secret.encode("utf-8"), body_bytes, hashlib.sha256).hexdigest()
        headers["X-Talos-Signature-256"] = f"sha256={sig}"

    status_code: int | None = None
    ok = False
    error: str | None = None
    try:
        async with httpx.AsyncClient(timeout=8.0, follow_redirects=False) as client:
            resp = await client.post(hook["url"], content=body_bytes, headers=headers)
            status_code = resp.status_code
            ok = 200 <= resp.status_code < 300
            if not ok:
                error = f"HTTP {resp.status_code}: {resp.text[:200]}"
    except (httpx.HTTPError, OSError, ValueError) as exc:
        error = str(exc)[:300]

    return store.record_delivery(
        hook["id"],
        event=event,
        status_code=status_code,
        ok=ok,
        error=error,
    )


async def dispatch_repo_webhooks(
    repo_root: Path,
    repo: str,
    event: str,
    payload: dict[str, Any],
) -> list[dict[str, Any]]:
    """Send `event` to all enabled repo webhooks subscribed to it."""
    store = CollabStore(repo_root)
    hooks = [
        h
        for h in store.list_webhooks(include_secret=True)
        if h.get("enabled") and (event in h.get("events", []) or event == "ping")
    ]
    if not hooks:
        return []
    results = await asyncio.gather(
        *(deliver_single_webhook(store, h, repo, event, payload) for h in hooks),
        return_exceptions=True,
    )
    out: list[dict[str, Any]] = []
    for item in results:
        if isinstance(item, dict):
            out.append(item)
        else:
            logger.warning("Webhook delivery error for %s/%s: %s", repo, event, item)
    return out


def schedule_repo_webhooks(
    repo_root: Path,
    repo: str,
    event: str,
    payload: dict[str, Any],
    *,
    loop: asyncio.AbstractEventLoop | None = None,
) -> None:
    """Fire-and-forget webhook dispatch from sync or async contexts."""
    def _launch() -> None:
        task = asyncio.create_task(dispatch_repo_webhooks(repo_root, repo, event, payload))
        task.add_done_callback(lambda t: t.exception() if not t.cancelled() else None)

    try:
        asyncio.get_running_loop()
        _launch()
    except RuntimeError:
        if loop is not None and not loop.is_closed():
            loop.call_soon_threadsafe(_launch)
