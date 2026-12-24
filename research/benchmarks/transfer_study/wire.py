from __future__ import annotations

import re
import socket
import threading
import time
import urllib.request
from collections import Counter
from pathlib import Path
from uuid import uuid4

BLOCK = 256 << 10
REQUEST = re.compile(rb'"([A-Z]+) (\S+) HTTP/[\d.]+" (\d{3})')
HASH = re.compile(r"[0-9a-f]{64}")
REPO = re.compile(r"^/(v1/repos|api/repos|bench)/[^/?]+")
DIRECT = urllib.request.build_opener(urllib.request.ProxyHandler({}))


class Relay:
    def __init__(self, target: int) -> None:
        self.target = target
        self.lock = threading.Lock()
        self.counts = Counter()
        self.active = 0
        self.listener = socket.create_server(("127.0.0.1", 0), backlog=64)
        self.port = self.listener.getsockname()[1]
        threading.Thread(target=self._accept, daemon=True).start()

    def _accept(self) -> None:
        while True:
            try:
                client, _ = self.listener.accept()
            except OSError:
                return
            with self.lock:
                self.counts["connections"] += 1
                self.active += 1
            threading.Thread(target=self._serve, args=(client,), daemon=True).start()

    def _serve(self, client: socket.socket) -> None:
        try:
            with client, socket.create_connection(("127.0.0.1", self.target)) as server:
                for end in (client, server):
                    end.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
                upward = threading.Thread(
                    target=self._pump, args=(client, server, "client_to_server_bytes"), daemon=True
                )
                upward.start()
                self._pump(server, client, "server_to_client_bytes")
                upward.join()
        except OSError:
            with self.lock:
                self.counts["relay_errors"] += 1
        finally:
            with self.lock:
                self.active -= 1

    def _pump(self, source: socket.socket, sink: socket.socket, key: str) -> None:
        how = socket.SHUT_WR
        try:
            while data := source.recv(BLOCK):
                with self.lock:
                    self.counts[key] += len(data)
                sink.sendall(data)
        except OSError:
            how = socket.SHUT_RDWR
            self._shutdown(source, how)
        self._shutdown(sink, how)

    @staticmethod
    def _shutdown(end: socket.socket, how: int) -> None:
        try:
            end.shutdown(how)
        except OSError:
            pass

    def snapshot(self) -> dict:
        names = ("connections", "client_to_server_bytes", "server_to_client_bytes", "relay_errors")
        with self.lock:
            return {name: self.counts[name] for name in names}

    def settle(self, timeout: float = 3.0) -> int:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            with self.lock:
                if not self.active:
                    return 0
            time.sleep(0.005)
        with self.lock:
            return self.active

    def close(self) -> None:
        self._shutdown(self.listener, socket.SHUT_RDWR)
        self.listener.close()


def route(method: str, target: str, status: str) -> str:
    path = HASH.sub(":hash", REPO.sub(r"/\1/:repo", target.partition("?")[0]))
    path = re.sub(r"/locks/\d+/", "/locks/:id/", path)
    return f"{method} {path} {status}"


class AccessLog:
    def __init__(self, path: Path, origin: str, health: str) -> None:
        self.path = path
        self.origin = origin
        self.health = health

    def fence(self, timeout: float = 5.0) -> tuple[int, int] | None:
        start = self.path.stat().st_size
        token = uuid4().hex.encode()
        with DIRECT.open(f"{self.origin}{self.health}?fence={token.decode()}", timeout=30) as reply:
            reply.read()
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            with self.path.open("rb") as stream:
                stream.seek(start)
                data = stream.read()
            position = data.find(token)
            end = data.find(b"\n", position)
            if position >= 0 and end >= 0:
                return start + data.rfind(b"\n", 0, position) + 1, start + end + 1
            time.sleep(0.005)
        return None

    def requests(self, start: int, end: int) -> dict:
        with self.path.open("rb") as stream:
            stream.seek(start)
            data = stream.read(end - start)
        found = [tuple(part.decode() for part in match) for match in REQUEST.findall(data)]
        return {
            "total": len(found),
            "methods": dict(sorted(Counter(method for method, _, _ in found).items())),
            "statuses": dict(sorted(Counter(status for _, _, status in found).items())),
            "routes": dict(sorted(Counter(route(*item) for item in found).items())),
        }
