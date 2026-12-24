from __future__ import annotations

import subprocess
import time
from dataclasses import dataclass, field
from pathlib import Path

from .corpus import guard
from .custody import Journal, Redactor, StudyError, Workspace, digest, file_sha256, write_once
from .measure import Command, Meter
from .servers import GitService, Service, TalosService
from .systems import Arm, adapters
from .trees import VerificationError, clone_usage, move_tree, usage, verify

FAILURES = (StudyError, VerificationError, OSError, subprocess.SubprocessError)


class OpFailed(StudyError):
    pass


@dataclass
class Context:
    prepared_path: Path
    prepared: dict
    plan: dict
    arms: dict[str, Arm]
    workspace: Workspace
    journal: Journal
    results: Path
    redactor: Redactor
    attachments: dict[str, str] = field(default_factory=dict)


class Unit:
    def __init__(self, context: Context, spec: dict) -> None:
        self.context = context
        self.spec = spec
        self.prepared = context.prepared
        self.arm = context.arms[spec["arm"]]
        self.transport: str | None = None
        self.service: Service | None = None
        self.ids: list[str] = []
        self.dir = context.workspace.unit(spec["id"])
        (self.dir / "scratch").mkdir()
        limits = context.plan["limits"]
        self.meter = Meter(self.dir / "scratch", cache=limits["cache"], timeout=limits["timeout_s"])
        self.identity = {
            "unit": spec["id"],
            "kind": spec["kind"],
            "arm": self.arm.name,
            "system": self.arm.system,
            "dataset": self.prepared["name"] if spec["kind"] == "workflow" else spec["kind"],
            "trial": spec["trial"],
        }
        self.evidence = {
            "limits": digest(limits),
            "inputs": self.prepared["inputs_digest"],
            "build": context.plan["builds"][self.arm.name]["digest"],
        }
        self.system = self.client("home")

    def client(self, name: str):
        home = self.dir / name
        home.mkdir(mode=0o700)
        system = adapters()[self.arm.system](self.arm.executable, home, self.prepared)
        system.setup()
        return system

    def append(self, record: dict) -> dict:
        body = {**self.identity, **record}
        return self.context.journal.append(self.context.redactor.apply(body))

    def note(self, about: str, **data) -> None:
        self.append({"type": "note", "about": about, "transport": self.transport, **data})

    def footprint(self, where: str, stage: str, value: dict) -> None:
        tag = {"where": where, "stage": stage, "transport": self.transport}
        self.append({"type": "footprint", **tag, "usage": value})

    def skip(self, name: str, reason: str, evidence: dict | None = None, revision=None) -> None:
        tag = {"op": name, "transport": self.transport, "revision": revision, "sample": 1}
        self.append({"type": "op", **tag, "skipped": reason, "capability": evidence})

    def setup(self, commands: list[Command]) -> None:
        for command in commands:
            result = subprocess.run(
                command.argv,
                cwd=command.cwd,
                env=command.env,
                stdin=subprocess.DEVNULL,
                capture_output=True,
                text=True,
                timeout=self.meter.timeout,
                check=False,
            )
            if result.returncode:
                detail = (result.stderr or result.stdout).strip()[-400:]
                raise StudyError(f"setup {' '.join(command.argv[:3])} failed: {detail}")

    def op(
        self, name: str, commands: list[Command], *, roots=(), revision=None, sample=1, **checks
    ) -> dict:
        result = self.meter.measure(commands, roots=roots, service=self.service)
        stdout = result.pop("stdout")
        record = {
            "type": "op",
            "op": name,
            "transport": self.transport,
            "revision": revision,
            "sample": sample,
            **self.evidence,
            **result,
        }
        if record["ok"] and "rejects" not in checks:
            self._check(record, stdout, checks)
        elif "rejects" in checks:
            self._check_rejection(record, stdout, checks["rejects"], checks["denied"])
            record["contract"] = checks.get("contract")
        recorded = self.append(record)
        if not record["ok"]:
            raise OpFailed(f"{name}: {recorded['error']}")
        return recorded

    def _check(self, record: dict, stdout: str, checks: dict) -> None:
        category = "verification"
        try:
            if restores := checks.get("restores"):
                root, files, options = restores
                record["verified"] = verify(root, files, **options)
            if (publishes := checks.get("publishes")) is not None:
                category = "publication"
                record["published"] = publishes()
            if (output := checks.get("output")) is not None:
                category = "output"
                if not output(stdout):
                    raise VerificationError("the command output does not match the workspace")
            if contract := checks.get("contract"):
                category = "contract"
                record["contract"] = contract() if callable(contract) else contract
        except FAILURES as exc:
            record.update(ok=False, category=category, error=f"{category}: {exc}")

    @staticmethod
    def _check_rejection(record: dict, stdout: str, required: bool, denied) -> None:
        record["outcome"] = "accepted" if record["ok"] else "rejected"
        message = "\n".join(step["stderr_tail"] for step in record["steps"])
        record["message"] = message[-600:]
        if record["ok"]:
            if required:
                record.update(ok=False, category="missed_lock", error="a locked path was accepted")
        elif record["category"] == "nonzero" and denied(record, f"{stdout}\n{message}"):
            record.update(ok=True, category="expected_rejection", error=None)

    def start_service(self, users: tuple[str, ...] = ("bench",)) -> Service:
        kind = TalosService if self.arm.system == "talos" else GitService
        relay = self.context.plan["limits"]["wire"] == "relay"
        self.service = kind(self.dir / "server", self.system, relay=relay)
        try:
            self.service.start(users)
        finally:
            for user, token in self.service.tokens.items():
                self.context.redactor.add(token, f"<{user} token>")
        self.context.redactor.add(self.service.origin, "<server>")
        self.system.setup(self.service.origin, ("bench", self.service.tokens["bench"]))
        overhead = self.service.round_trips()
        self.note("server", **self.service.describe(), round_trip_s=overhead)
        return self.service

    def stop_service(self) -> None:
        service, self.service = self.service, None
        if service is None:
            return
        service.stop()
        if service.log.exists():
            name = f"{self.spec['id']}-server.log"
            text = self.context.redactor.text(service.log.read_text(errors="replace"))
            write_once(self.context.results / name, text.encode())
            self.context.attachments[name] = file_sha256(self.context.results / name)

    def ingest(self, origin: Path) -> None:
        previous: dict = {}
        blobs = self.context.prepared_path / "blobs"
        topology = self.prepared["topology"] or {}
        merge = topology.get("merge")
        for index, revision in enumerate(self.prepared["revisions"], 1):
            files, roots = revision["files"], (origin, blobs)
            if merge and merge["revision"] == index:
                commands = self.system.merge(origin, merge["branch"])
                checked = (origin, files, {})
                self.op("ingest.merge", commands, roots=roots, revision=index, restores=checked)
            else:
                self.note("staging", revision=index, **move_tree(origin, previous, files, blobs))
                commands = self.system.add(origin, revision.get("lazy", ()))
                self.op("ingest.add", commands, roots=roots, revision=index)
                message = f"Revision {index:02d} {revision['label']}"
                commands = self.system.commit(origin, message)
                self.op("ingest.commit", commands, roots=roots, revision=index)
            self.ids.append(self.system.head(origin))
            if merge and merge["revision"] == index:
                self._check_merge(origin, merge["branch"])
            self._check_tracked(origin, files, index)
            for branch in topology.values():
                if branch["base"] == index:
                    self._side_branch(origin, branch, files, blobs)
            self.footprint("origin.store", f"r{index:02d}", usage([origin / self.system.meta]))
            previous = files

    def _check_merge(self, origin: Path, branch: str) -> None:
        previous, merged = self.ids[-2:]
        parents = self.system.ancestry(origin, merged)[merged]
        if parents != [previous, self.system.branch_tip(origin, branch)]:
            raise StudyError(f"the merge of {branch} does not join both branch tips")

    def _check_tracked(self, origin: Path, files: dict, index: int) -> None:
        tracked = self.system.tracked(origin)
        if tracked != set(files):
            raise StudyError(f"tracked paths differ at {index}: {sorted(tracked ^ set(files))[:5]}")
        if (pointers := self.system.check_pointers(origin, sorted(files))) is not None:
            self.note("pointers", revision=index, **pointers)

    def _side_branch(self, origin: Path, branch: dict, base: dict, blobs: Path) -> None:
        self.system.start_branch(origin, branch["branch"], self.ids[-1])
        move_tree(origin, base, branch["files"], blobs)
        self.setup(self.system.add(origin))
        self.setup(self.system.commit(origin, f"Work on {branch['branch']}"))
        self._check_tracked(origin, branch["files"], branch["base"])
        self.system.switch(origin, "main")
        verify(origin, base)

    def local_history(self, origin: Path) -> None:
        system = self.system
        clean = system.reports_clean
        self.op("status.clean", system.status(origin), roots=(origin,), output=clean)
        self.op("log.full", system.log(origin), roots=(origin,), output=bool)
        if len(self.ids) > 1:
            commands = system.diff(origin, self.ids[0], self.ids[-1])
            self.op("diff.first_last", commands, roots=(origin,), output=bool)
        self.footprint("origin", "ingest", clone_usage(origin, system.meta))

    def maintenance(self, origin: Path) -> None:
        files = self.prepared["revisions"][-1]["files"]
        checked, contracts = (origin, files, {}), self.system.upkeep()
        collect, inspect = self.system.gc(origin), self.system.fsck(origin)
        self.op("gc", collect, roots=(origin,), restores=checked, contract=contracts["gc"])
        self.footprint("origin", "gc", clone_usage(origin, self.system.meta))
        self.op("fsck", inspect, roots=(origin,), contract=contracts["fsck"])

    def workflow(self) -> list[str]:
        from .remote_flow import remote_flow

        origin = self.dir / "origin"
        origin.mkdir()
        self.system.init(origin)
        self.ingest(origin)
        self.local_history(origin)
        problems = []
        for transport in self.context.plan["transports"]:
            self.transport = transport
            try:
                remote_flow(self, origin)
            except FAILURES as exc:
                problems.append(f"{transport}: {exc}")
            finally:
                self.stop_service()
                self.transport = None
        self.maintenance(origin)
        return problems

    def run(self) -> str:
        from .probes import lock_unit, startup_unit

        self.append({"type": "unit_start", "monotonic_ns": time.monotonic_ns()})
        status, problems = "interrupted", []
        actions = {
            "workflow": self.workflow,
            "startup": lambda: startup_unit(self),
            "locks": lambda: lock_unit(self),
        }
        try:
            self.note("configuration", settings=self.system.settings())
            problems = actions[self.spec["kind"]]()
            status = "failed" if problems else "complete"
        except FAILURES as exc:
            status, problems = "failed", [str(exc)]
        finally:
            self.transport = None
            self.stop_service()
            self._guard_inputs()
            self.context.workspace.remove(self.dir)
            closing = {"type": "unit_end", "status": status, "problems": problems}
            self.append({**closing, "monotonic_ns": time.monotonic_ns()})
        return status

    def _guard_inputs(self) -> None:
        try:
            result = {"ok": True, **guard(self.context.prepared_path, self.prepared)}
        except FAILURES as exc:
            result = {"ok": False, "error": str(exc)}
        self.append({"type": "guard", **result})
