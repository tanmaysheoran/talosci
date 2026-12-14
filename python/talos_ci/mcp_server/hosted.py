"""Route MCP requests through the hosted repository API as the token owner."""

import json
from urllib.parse import quote

import httpx
from websockets.sync.client import connect

from talos_ci.protection import DEFAULT_PROTECTED_BRANCHES, check_branch_update
from talos_ci.remote.http import HttpRemoteBackend, response_ok


class HostedMcpService:
    def __init__(self, url: str, rev: str = "HEAD") -> None:
        with httpx.Client() as client:
            remote = HttpRemoteBackend(url, client=client)
        self.api = remote.base.replace("/v1/repos/", "/api/repos/", 1)
        self.ws = remote.base.replace("/v1/repos/", "/ws/repos/", 1).replace("http", "ws", 1)
        self.headers = {"Authorization": f"Bearer {remote.token}"}
        self.rev = rev

    def request(self, endpoint: str, params: dict | None = None, body: dict | None = None):
        with httpx.Client(headers=self.headers, timeout=30) as client:
            url = f"{self.api}/{endpoint}"
            response = client.get(url, params=params) if body is None else client.post(url, json=body)
            return response_ok(response)

    def repo_status(self) -> dict:
        result = self.request("status").json()
        return {**result, "protected_branches": sorted(DEFAULT_PROTECTED_BRANCHES)}

    def list_snapshots(self, branch=None, limit=20) -> list:
        params = {"limit": max(1, min(200, limit))}
        if branch:
            params["branch"] = branch
        return self.request("snapshots", params).json()["snapshots"]

    def diff_snapshots(self, base_ref, head_ref) -> dict:
        return self.request("diff", {"base": base_ref, "head": head_ref, "heatmap": "false", "traces": "false"}).json()

    def trace_lineage(self, ref, target) -> dict:
        return self.request("lineage", {"rev": ref, "target": target}).json()

    def explain_gate_failure(self, ref="HEAD") -> dict:
        return self.request("gates", {"rev": ref}).json()

    def query_audit_ledger(self, limit=50, actor_type=None) -> dict:
        params = {"limit": max(1, min(500, limit))}
        if actor_type:
            params["actor_type"] = actor_type
        return self.request("audit", params).json()

    def run_pipeline_guarded(self, *, profile="fast", commit_message=None, max_atr_units=None) -> dict:
        if commit_message:
            branch = self.repo_status()["status"]["branch"] if self.rev == "HEAD" else self.rev
            check_branch_update(branch, actor_type="agent")
        if max_atr_units is not None and max_atr_units <= 0:
            raise ValueError("max_atr_units must be positive")
        job = self.request("runs", body={
            "rev": self.rev, "profile": profile, "actor_type": "agent",
            "commit_message": commit_message, "max_atr_units": max_atr_units,
        }).json()
        url = f"{self.ws}/runs/{quote(job['id'], safe='')}"
        with connect(url, additional_headers=self.headers, max_size=16 * 1024 * 1024) as stream:
            for message in stream:
                event = json.loads(message)
                if event["type"] == "error":
                    raise RuntimeError(event["message"])
                if event["type"] == "done":
                    return event["meta"]["report"]
        raise RuntimeError("The Talos run event stream closed before completion.")

    def propose_sweep(self, **_options):
        raise ValueError("Use a local checkout with the MCP server for design sweeps.")

    def generate_report(self, base_ref, head_ref, format="markdown") -> str:
        return self.request("report", {"base": base_ref, "head": head_ref, "format": format}).text

    def resource_repo_status(self) -> str:
        return json.dumps(self.repo_status(), indent=2)

    def resource_dag_current(self) -> str:
        return json.dumps(self.request("dag", {"rev": self.rev}).json(), indent=2)

    def resource_audit_budget(self) -> str:
        return json.dumps(self.query_audit_ledger(limit=100), indent=2)

    def resource_snapshot_summary(self, snapshot_id) -> str:
        return json.dumps(self.request("snapshot", {"rev": snapshot_id}).json(), indent=2)
