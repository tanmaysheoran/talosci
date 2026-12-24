from __future__ import annotations

import json
import os
import secrets
import signal
import socket
import statistics
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

from .custody import PACKAGE, StudyError
from .measure import ProcessCounters
from .wire import DIRECT, AccessLog, Relay

READY_SECONDS = 60.0


def free_port() -> int:
    with socket.create_server(("127.0.0.1", 0)) as probe:
        return probe.getsockname()[1]


def api(method: str, url: str, *, body=None, token: str | None = None) -> dict:
    data = None if body is None else json.dumps(body).encode()
    headers = {"X-Talos-Request": "1", "Content-Type": "application/json"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    request = urllib.request.Request(url, data=data, method=method, headers=headers)
    try:
        with DIRECT.open(request, timeout=60) as response:
            raw = response.read()
    except urllib.error.HTTPError as exc:
        detail = exc.read(300).decode(errors="replace")
        raise StudyError(f"server setup request failed with {exc.code}: {detail}") from exc
    return json.loads(raw) if raw else {}


class Service:
    kind = ""
    health = "/health"

    def __init__(self, directory: Path, system, *, relay: bool) -> None:
        directory.mkdir(mode=0o700)
        self.directory = directory
        self.system = system
        self.use_relay = relay
        self.log = directory / "server.log"
        self.process: subprocess.Popen | None = None
        self.relay: Relay | None = None
        self.tokens: dict[str, str] = {}
        self.port = 0
        (directory / "home").mkdir()
        self.env = {**system.env(directory / "home"), "PYTHONUNBUFFERED": "1"}

    def command(self, port: int) -> list[str]:
        raise NotImplementedError

    def prepare(self, users: tuple[str, ...]) -> None:
        pass

    def register(self, users: tuple[str, ...]) -> None:
        pass

    def start(self, users: tuple[str, ...] = ("bench",)) -> None:
        self.prepare(users)
        for _ in range(3):
            self.port = free_port()
            with self.log.open("ab") as stream:
                self.process = subprocess.Popen(
                    self.command(self.port),
                    cwd=self.directory,
                    env=self.env,
                    stdin=subprocess.DEVNULL,
                    stdout=stream,
                    stderr=subprocess.STDOUT,
                    start_new_session=True,
                )
            if self._ready():
                break
            self._terminate()
        else:
            tail = self.log.read_text(errors="replace")[-600:]
            raise StudyError(f"the {self.kind} server did not start: {tail}")
        self.register(users)
        self.relay = Relay(self.port) if self.use_relay else None
        self.access = AccessLog(self.log, self.direct, self.health)

    def _ready(self) -> bool:
        deadline = time.monotonic() + READY_SECONDS
        while time.monotonic() < deadline and self.process.poll() is None:
            try:
                with DIRECT.open(f"{self.direct}{self.health}", timeout=5):
                    return True
            except (urllib.error.URLError, OSError):
                time.sleep(0.05)
        return False

    def _terminate(self) -> None:
        if self.process is None or self.process.poll() is not None:
            return
        os.killpg(self.process.pid, signal.SIGTERM)
        try:
            self.process.wait(20)
        except subprocess.TimeoutExpired:
            os.killpg(self.process.pid, signal.SIGKILL)
            self.process.wait()

    def stop(self) -> None:
        if self.relay is not None:
            self.relay.close()
        self._terminate()

    @property
    def direct(self) -> str:
        return f"http://127.0.0.1:{self.port}"

    @property
    def origin(self) -> str:
        return f"http://127.0.0.1:{self.relay.port if self.relay else self.port}"

    def round_trips(self, count: int = 15) -> dict[str, float]:
        medians = {}
        for name, origin in (("direct", self.direct), ("measured_path", self.origin)):
            samples = []
            for _ in range(count):
                start = time.perf_counter()
                with DIRECT.open(f"{origin}{self.health}", timeout=30) as reply:
                    reply.read()
                samples.append(time.perf_counter() - start)
            medians[name] = statistics.median(samples)
        return medians

    def open_window(self) -> dict:
        if self.process.poll() is not None:
            raise StudyError(f"the {self.kind} server exited during the trial")
        fence = self.access.fence()
        counters = ProcessCounters(self.process.pid)
        return {
            "fence": fence,
            "counters": counters,
            "before": counters.begin(),
            "relay": self.relay.snapshot() if self.relay else None,
        }

    def close_window(self, window: dict) -> dict:
        wire = None
        if self.relay:
            lingering = self.relay.settle()
            after = self.relay.snapshot()
            wire = {key: after[key] - window["relay"][key] for key in after}
            wire.update(method="loopback relay", open_after=lingering)
        if self.process.poll() is not None:
            return {"server": None, "requests": None, "wire": wire}
        server = window["counters"].finish(window["before"])
        fence = self.access.fence()
        requests = None
        if fence and window["fence"]:
            requests = self.access.requests(window["fence"][1], fence[0])
        return {"server": server, "requests": requests, "wire": wire}


class TalosService(Service):
    kind = "talos"
    health = "/api/health"

    def command(self, port: int) -> list[str]:
        data = self.directory / "data"
        serve = [self.system.executable, "serve", "--data", str(data), "--accounts"]
        return [*serve, "--host", "127.0.0.1", "--port", str(port)]

    def prepare(self, users) -> None:
        (self.directory / "data").mkdir()

    def register(self, users: tuple[str, ...]) -> None:
        for user in users:
            password = secrets.token_urlsafe(24)
            argv = [self.system.executable, "server", "user", "add", user]
            argv += ["--data", str(self.directory / "data")]
            result = subprocess.run(
                [*argv, *(["--admin"] if user == "bench" else [])],
                input=f"{password}\n{password}\n",
                cwd=self.directory,
                env=self.env,
                capture_output=True,
                text=True,
                start_new_session=True,
                timeout=60,
                check=False,
            )
            if result.returncode:
                raise StudyError(f"cannot create a study account: {result.stderr[-300:]}")
            body = {"username": user, "password": password, "token_label": "transfer-study"}
            self.tokens[user] = api("POST", f"{self.direct}/api/session", body=body)["token"]

    def create_repo(self, name: str) -> str:
        token = self.tokens["bench"]
        api("POST", f"{self.direct}/api/projects", body={"name": name}, token=token)
        return f"{self.origin}/{name}"

    def roots(self, name: str) -> list[Path]:
        return [self.directory / "data/repos" / name]

    def capabilities(self, name: str) -> list[str]:
        url = f"{self.direct}/v1/repos/{name}"
        return sorted(api("GET", url, token=self.tokens["bench"]).get("capabilities", []))

    def grant(self, name: str, user: str) -> str:
        url = f"{self.direct}/api/admin/repos/{name}/members"
        body = {"username": user, "role": "admin"}
        api("PUT", url, body=body, token=self.tokens["bench"])
        return "admin"

    def delete_branch(self, name: str, branch: str) -> None:
        url = f"{self.direct}/api/repos/{name}/branches?name={branch}&force=true"
        api("DELETE", url, token=self.tokens["bench"])

    def describe(self) -> dict:
        return {
            "implementation": "talos serve --accounts",
            "isolation": "host process on 127.0.0.1, no container",
            "tls": False,
        }


class GitService(Service):
    kind = "git"

    def prepare(self, users: tuple[str, ...]) -> None:
        self.tokens = {user: secrets.token_hex(20) for user in users}
        path = self.directory / "users.json"
        path.touch(mode=0o600)
        path.write_text(json.dumps(self.tokens))
        (self.directory / "data").mkdir()

    def command(self, port: int) -> list[str]:
        server = [sys.executable, "-I", "-S", str(PACKAGE / "git_http.py")]
        options = ["--root", str(self.directory / "data"), "--port", str(port)]
        return [*server, *options, "--users", str(self.directory / "users.json")]

    def create_repo(self, name: str) -> str:
        path = self.directory / "data/repos" / f"{name}.git"
        self.system.create_fs_remote(path)
        return f"{self.origin}/bench/{name}.git"

    def roots(self, name: str) -> list[Path]:
        data = self.directory / "data"
        return [data / "repos" / f"{name}.git", data / "lfs"]

    def capabilities(self, name: str) -> list[str]:
        return ["shallow", "filter", "lfs-basic", "lfs-locks"]

    def grant(self, name: str, user: str) -> str:
        return "write"

    def describe(self) -> dict:
        return {
            "implementation": "git http-backend with a minimal LFS object and lock API",
            "isolation": "host process on 127.0.0.1, no container",
            "tls": False,
            "limitation": "a laboratory peer; use a pinned Git LFS server for product claims",
        }
