import argparse
import base64
import hashlib
import hmac
import json
import os
import re
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit

REPO = re.compile(r"/bench/([A-Za-z0-9][A-Za-z0-9._-]*)\.git(/.*)")
OBJECT = re.compile(r"/lfs/([0-9a-f]{64})")
UNLOCK = re.compile(r"/info/lfs/locks/([0-9]+)/unlock")
LFS_JSON = "application/vnd.git-lfs+json"
GIT_ROUTES = {"/info/refs", "/git-upload-pack", "/git-receive-pack"}
BLOCK = 1 << 20
CONTROL_LIMIT = 8 << 20


class Rejected(Exception):
    def __init__(self, status: int, message: str, **extra) -> None:
        super().__init__(message)
        self.status = status
        self.body = {"message": message, **extra}


class LabServer(ThreadingHTTPServer):
    daemon_threads = True
    request_queue_size = 64

    def __init__(self, port: int, root: Path, users: dict[str, str]) -> None:
        super().__init__(("127.0.0.1", port), Handler)
        self.root = root
        self.users = users
        self.guard = threading.Lock()
        self.locks: dict[str, list[dict]] = {}
        self.sequence = 0


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    disable_nagle_algorithm = True

    def log_message(self, *_args) -> None:
        pass

    def log_request(self, code="-", size="-") -> None:
        address = f"{self.client_address[0]}:{self.client_address[1]}"
        line = f'INFO:     {address} - "{self.command} {self.path} HTTP/1.1" {int(code)}\n'
        with self.server.guard:
            os.write(1, line.encode())

    def do_GET(self) -> None:
        self.route()

    def do_POST(self) -> None:
        self.route()

    def do_PUT(self) -> None:
        self.route()

    def route(self) -> None:
        self.unread = True
        try:
            parts = urlsplit(self.path)
            if parts.path == "/health":
                self.reply(200, {"ok": True})
                return
            match = REPO.fullmatch(parts.path)
            if match is None or not (self.server.root / "repos" / f"{match[1]}.git").is_dir():
                raise Rejected(404, "Repository not found.")
            name, rest = match[1], match[2]
            if rest in GIT_ROUTES:
                self.git(name, rest, parts.query)
            elif found := OBJECT.fullmatch(rest):
                self.lfs_object(name, found[1])
            elif rest == "/info/lfs/objects/batch" and self.command == "POST":
                self.batch(name)
            elif rest.startswith("/info/lfs/locks"):
                self.lock_api(name, rest)
            else:
                raise Rejected(404, "Route not found.")
        except Rejected as exc:
            self.reply(exc.status, exc.body)

    def account(self, required: bool) -> str | None:
        scheme, _, encoded = self.headers.get("Authorization", "").partition(" ")
        if scheme.lower() == "basic":
            try:
                name, _, token = base64.b64decode(encoded).decode().partition(":")
            except ValueError as exc:
                raise Rejected(401, "Malformed credentials.") from exc
            expected = self.server.users.get(name, "")
            if expected and hmac.compare_digest(token, expected):
                return name
            raise Rejected(401, "Invalid credentials.")
        if required:
            raise Rejected(401, "Log in to write.")
        return None

    def body(self):
        self.unread = False
        if "chunked" in self.headers.get("Transfer-Encoding", "").lower():
            while size := int(self.rfile.readline(64).split(b";")[0], 16):
                yield from self.exactly(size)
                self.rfile.readline(8)
            while self.rfile.readline(8192).strip():
                pass
            return
        yield from self.exactly(int(self.headers.get("Content-Length") or 0))

    def exactly(self, remaining: int):
        while remaining:
            data = self.rfile.read(min(remaining, BLOCK))
            if not data:
                raise ConnectionError("request body ended early")
            remaining -= len(data)
            yield data

    def control(self) -> dict:
        data = bytearray()
        for part in self.body():
            data += part
            if len(data) > CONTROL_LIMIT:
                raise Rejected(413, "Control request is too large.")
        try:
            return json.loads(data)
        except ValueError as exc:
            raise Rejected(422, "Expected a JSON body.") from exc

    def reply(self, status: int, value: dict) -> None:
        data = json.dumps(value).encode()
        self.send_response(status)
        if status == 401:
            self.send_header("WWW-Authenticate", 'Basic realm="lab"')
        self.send_header("Content-Type", LFS_JSON)
        self.send_header("Content-Length", str(len(data)))
        length = self.headers.get("Content-Length") or "0"
        if self.unread and (length != "0" or self.headers.get("Transfer-Encoding")):
            self.send_header("Connection", "close")
            self.close_connection = True
        self.end_headers()
        self.wfile.write(data)

    def git(self, name: str, rest: str, query: str) -> None:
        writing = rest == "/git-receive-pack" or "service=git-receive-pack" in query
        user = self.account(writing)
        scratch = self.server.root / "tmp"
        with tempfile.TemporaryFile(dir=scratch) as spool:
            for part in self.body():
                spool.write(part)
            length = spool.tell()
            spool.seek(0)
            env = {
                "PATH": os.environ["PATH"],
                "HOME": os.environ["HOME"],
                "GIT_CONFIG_GLOBAL": "/dev/null",
                "GIT_CONFIG_NOSYSTEM": "1",
                "GIT_PROJECT_ROOT": str(self.server.root / "repos"),
                "GIT_HTTP_EXPORT_ALL": "1",
                "PATH_INFO": f"/{name}.git{rest}",
                "QUERY_STRING": query,
                "REQUEST_METHOD": self.command,
                "CONTENT_TYPE": self.headers.get("Content-Type", ""),
                "CONTENT_LENGTH": str(length),
                "HTTP_CONTENT_ENCODING": self.headers.get("Content-Encoding", ""),
                "GIT_PROTOCOL": self.headers.get("Git-Protocol", ""),
                "REMOTE_ADDR": self.client_address[0],
                **({"REMOTE_USER": user} if user else {}),
            }
            with subprocess.Popen(
                ["git", "http-backend"], stdin=spool, stdout=subprocess.PIPE, env=env
            ) as backend:
                self.relay_cgi(backend.stdout)

    def relay_cgi(self, output) -> None:
        status, headers = 200, []
        while line := output.readline().strip():
            key, _, value = line.decode("latin-1").partition(":")
            if key.lower() == "status":
                status = int(value.split()[0])
            else:
                headers.append((key, value.strip()))
        self.send_response(status)
        for key, value in headers:
            self.send_header(key, value)
        self.send_header("Transfer-Encoding", "chunked")
        self.end_headers()
        while data := output.read1(BLOCK):
            self.wfile.write(f"{len(data):x}\r\n".encode() + data + b"\r\n")
        self.wfile.write(b"0\r\n\r\n")

    def object_path(self, oid: str) -> Path:
        return self.server.root / "lfs" / oid[:2] / oid

    def lfs_object(self, name: str, oid: str) -> None:
        path = self.object_path(oid)
        if self.command == "PUT":
            self.account(True)
            path.parent.mkdir(parents=True, exist_ok=True)
            checksum = hashlib.sha256()
            fd, partial = tempfile.mkstemp(dir=path.parent)
            try:
                with os.fdopen(fd, "wb") as stream:
                    for part in self.body():
                        checksum.update(part)
                        stream.write(part)
                    stream.flush()
                    os.fsync(stream.fileno())
                if checksum.hexdigest() != oid:
                    raise Rejected(422, "Object bytes do not match their identity.")
                os.replace(partial, path)
            finally:
                Path(partial).unlink(missing_ok=True)
            self.reply(200, {})
            return
        if self.command != "GET" or not path.is_file():
            raise Rejected(404, "Object not found.")
        with path.open("rb") as stream:
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Length", str(path.stat().st_size))
            self.end_headers()
            while data := stream.read(BLOCK):
                self.wfile.write(data)

    def batch(self, name: str) -> None:
        request = self.control()
        operation = request.get("operation")
        if operation not in {"upload", "download"}:
            raise Rejected(422, "Unknown batch operation.")
        self.account(operation == "upload")
        authorization = self.headers.get("Authorization")
        header = {"Authorization": authorization} if authorization else {}
        base = f"http://{self.headers['Host']}/bench/{name}.git/lfs"
        objects = []
        for item in request.get("objects", []):
            oid, size = item["oid"], item["size"]
            if not OBJECT.fullmatch(f"/lfs/{oid}"):
                raise Rejected(422, "Invalid object identity.")
            path = self.object_path(oid)
            held = path.is_file() and path.stat().st_size == size
            row = {"oid": oid, "size": size, "authenticated": True}
            if held is (operation == "download"):
                row["actions"] = {operation: {"href": f"{base}/{oid}", "header": header}}
            elif operation == "download":
                row["error"] = {"code": 404, "message": "Object not found."}
            objects.append(row)
        self.reply(200, {"transfer": "basic", "hash_algo": "sha256", "objects": objects})

    def lock_api(self, name: str, rest: str) -> None:
        request = self.control() if self.command == "POST" else {}
        user = self.account(True)
        with self.server.guard:
            held = self.server.locks.setdefault(name, [])
            status, value = self.lock_action(held, rest, request, user)
        self.reply(status, value)

    def lock_action(self, held: list, rest: str, request: dict, user: str) -> tuple[int, dict]:
        if self.command == "GET" and rest == "/info/lfs/locks":
            return 200, {"locks": held}
        if rest == "/info/lfs/locks/verify":
            ours = [lock for lock in held if lock["owner"]["name"] == user]
            return 200, {"ours": ours, "theirs": [lock for lock in held if lock not in ours]}
        if match := UNLOCK.fullmatch(rest):
            for lock in held:
                if lock["id"] == match[1]:
                    if lock["owner"]["name"] != user and not request.get("force"):
                        return 403, {"message": "Another account holds this lock."}
                    held.remove(lock)
                    return 200, {"lock": lock}
            return 404, {"message": "Lock not found."}
        if self.command == "POST" and rest == "/info/lfs/locks":
            for lock in held:
                if lock["path"] == request["path"]:
                    return 409, {"lock": lock, "message": "Path is already locked."}
            self.server.sequence += 1
            lock = {
                "id": str(self.server.sequence),
                "path": request["path"],
                "locked_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
                "owner": {"name": user},
            }
            held.append(lock)
            return 201, {"lock": lock}
        return 404, {"message": "Route not found."}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--users", type=Path, required=True)
    args = parser.parse_args()
    for name in ("repos", "lfs", "tmp"):
        (args.root / name).mkdir(exist_ok=True)
    LabServer(args.port, args.root, json.loads(args.users.read_text())).serve_forever()


if __name__ == "__main__":
    main()
