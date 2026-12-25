import json
import socket
import subprocess
import sys
from pathlib import Path

import uvicorn
from talos_ci import TalosRepository
from talos_ci.server import ServerSettings, create_app

SWITCHES = {"group": "group_install", "preflight": "publication_preflight"}


def certificate(root: Path) -> tuple[Path, Path]:
    key, cert = root / "key.pem", root / "cert.pem"
    command = ["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1"]
    command += ["-subj", "/CN=localhost", "-addext", "subjectAltName=IP:127.0.0.1"]
    command += ["-keyout", str(key), "-out", str(cert)]
    subprocess.run(command, check=True, capture_output=True)
    return key, cert


def main(root: Path, enabled: list[str]) -> None:
    options = {field: name in enabled for name, field in SWITCHES.items()}
    if enabled == ["defaults"]:
        options = {}
    app = create_app(ServerSettings(data_dir=root / "data", accounts_enabled=True, **options))
    app.state.accounts.add_user("owner", "temporary password", admin=True)
    token = app.state.accounts.issue_token("owner", "transfer")["token"]
    TalosRepository.init(root / "data/repos/wing")
    key, cert = certificate(root)
    listener = socket.socket()
    listener.bind(("127.0.0.1", 0))
    origin = f"https://127.0.0.1:{listener.getsockname()[1]}"
    print(json.dumps({"origin": origin, "token": token, "cert": str(cert)}), flush=True)
    config = uvicorn.Config(
        app, ssl_certfile=str(cert), ssl_keyfile=str(key), log_level="error", lifespan="off"
    )
    uvicorn.Server(config).run(sockets=[listener])


if __name__ == "__main__":
    main(Path(sys.argv[1]), sys.argv[2:])
