#!/usr/bin/env python3
from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import lzma
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

import archive
import fixtures
from cases import FILESYSTEMS, TEST_NAME

ROOT = Path(__file__).resolve().parents[2]
CARGO = ["cargo", "test", "--locked", "-p", "talos-core", "--lib", "--no-run",
         "--message-format=json", "--config", "profile.test.opt-level=1"]
DRIVERS = ("virtio_pci", "virtio_blk")
PACKAGES = ("busybox-static", "e2fsprogs", "kmod", "linux-image-amd64", "qemu-system-x86",
            "util-linux", "xfsprogs")
SOURCES = ("Cargo.toml", "Cargo.lock", "crates", "scripts/durability")


class PrerequisiteError(RuntimeError):
    pass


def output(*command: str | Path) -> str:
    try:
        return subprocess.run(
            [str(part) for part in command], check=True, capture_output=True, text=True, cwd=ROOT
        ).stdout
    except FileNotFoundError as exc:
        raise PrerequisiteError(f"required tool '{command[0]}' is not installed") from exc
    except subprocess.CalledProcessError as exc:
        raise PrerequisiteError(f"{command[0]} failed: {exc.stderr.strip()}") from exc


def source_files() -> list[Path]:
    files = []
    for name in SOURCES:
        path = ROOT / name
        files += [path] if path.is_file() else [item for item in path.rglob("*") if item.is_file()]
    return sorted(item for item in files if not {"__pycache__", "target"} & set(item.parts))


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def source_digest() -> str:
    total = hashlib.sha256()
    for path in source_files():
        total.update(f"{path.relative_to(ROOT)}\0{digest(path.read_bytes())}\n".encode())
    return total.hexdigest()


def test_binary(messages: str) -> Path:
    found = set()
    for line in messages.splitlines():
        message = json.loads(line) if line.startswith("{") else {}
        if (
            message.get("reason") == "compiler-artifact"
            and message["target"]["name"] == "talos_core"
            and "lib" in message["target"]["kind"]
            and message["profile"]["test"]
            and message.get("executable")
        ):
            found.add(message["executable"])
    if len(found) != 1:
        raise PrerequisiteError(f"Cargo reported {len(found)} talos-core library test binaries")
    binary = Path(found.pop())
    listed = output(binary, TEST_NAME, "--ignored", "--exact", "--list")
    if f"{TEST_NAME}: test" not in listed.splitlines():
        raise PrerequisiteError(f"the test binary does not contain '{TEST_NAME}'")
    return binary


def read_messages(path: Path | None) -> str:
    if path is None:
        return output(*CARGO)
    built = path.stat().st_mtime
    newer = [item for item in source_files() if item.suffix in {".rs", ".toml", ".lock"}
             and item.stat().st_mtime > built]
    if newer:
        raise PrerequisiteError(f"{newer[0].relative_to(ROOT)} changed after the test build")
    return path.read_text()


def kernel(requested: Path | None) -> tuple[Path, str]:
    images = [requested] if requested else sorted(Path("/boot").glob("vmlinuz-*"), reverse=True)
    for image in images:
        release = image.name.removeprefix("vmlinuz-")
        if (Path("/lib/modules") / release).is_dir():
            return image, release
    raise PrerequisiteError("no guest kernel with a matching module tree is installed")


def decompressed(path: Path) -> bytes:
    if path.suffix == ".xz":
        return lzma.decompress(path.read_bytes())
    if path.suffix == ".gz":
        return gzip.decompress(path.read_bytes())
    if path.suffix == ".zst":
        return subprocess.run(["zstd", "-dcq", path], check=True, capture_output=True).stdout
    return path.read_bytes()


def modules(release: str) -> list[archive.Entry]:
    entries = []
    for filesystem in FILESYSTEMS:
        order: dict[str, Path] = {}
        for name in (*DRIVERS, filesystem):
            for line in output("modprobe", "-S", release, "--show-depends", name).splitlines():
                if line.startswith("insmod "):
                    path = Path(line.split()[1])
                    order.setdefault(path.name.split(".ko")[0] + ".ko", path)
        entries += [
            archive.file(f"modules/{name}", decompressed(path)) for name, path in order.items()
        ]
        listed = "".join(f"{name}\n" for name in order)
        entries.append(archive.file(f"modules/{filesystem}", listed.encode()))
    return entries


def libraries(binary: Path) -> list[archive.Entry]:
    entries = []
    for line in output("ldd", binary).splitlines():
        match = re.search(r"(?:=> )?(/\S+) \(0x", line)
        if match:
            entries.append(archive.file(match[1].lstrip("/"), Path(match[1]).read_bytes(), 0o755))
        elif "not found" in line:
            raise PrerequisiteError(f"runtime library is missing: {line.strip()}")
    return entries


def compiler(binary: Path) -> str:
    match = re.search(rb"rustc version [ -~]+", binary.read_bytes())
    return match[0].decode() if match else "unknown"


def packages() -> dict[str, str]:
    if shutil.which("dpkg-query") is None:
        return {}
    listed = output("dpkg-query", "-W", "-f", "${Package}\t${Version}\n", *PACKAGES)
    return dict(line.split("\t") for line in listed.splitlines())


def programs() -> dict[str, Path]:
    found = {}
    for name in ("busybox", "blkid"):
        path = shutil.which(name, path=f"{os.environ.get('PATH', '')}:/usr/sbin:/sbin")
        if path is None:
            raise PrerequisiteError(f"required tool '{name}' is not installed")
        found[name] = Path(path)
    return found


def build(destination: Path, messages: Path | None, image: Path | None) -> dict:
    tools = programs()
    binary = test_binary(read_messages(messages))
    image, release = kernel(image)
    destination.mkdir(parents=True, exist_ok=True)
    stripped = destination / "talos-tests"
    output("strip", "-o", stripped, binary)
    entries = [
        archive.console(),
        *(archive.file(f"bin/{name}", path.read_bytes(), 0o755) for name, path in tools.items()),
        archive.file("init", (ROOT / "scripts/durability/guest-init.sh").read_bytes(), 0o755),
        archive.file("talos-tests", stripped.read_bytes(), 0o755),
        *libraries(binary),
        *libraries(tools["blkid"]),
        *modules(release),
        *(archive.file(f"fixtures/{name}", data) for name, data in fixtures.build().items()),
    ]
    initramfs = archive.pack(entries)
    (destination / "initramfs.cpio").write_bytes(initramfs)
    shutil.copyfile(image, destination / "vmlinuz")
    manifest = {
        "revision": output("git", "rev-parse", "HEAD").strip(),
        "modified": bool(output("git", "status", "--porcelain", "--", *SOURCES).strip()),
        "source_digest": source_digest(),
        "lockfile_digest": digest((ROOT / "Cargo.lock").read_bytes()),
        "compiler": compiler(binary),
        "test_binary": str(binary.relative_to(ROOT)),
        "test_binary_digest": digest(binary.read_bytes()),
        "guest_kernel": release,
        "kernel_digest": digest(image.read_bytes()),
        "initramfs_digest": digest(initramfs),
        "fixture_seed": fixtures.SEED,
        "packages": packages(),
    }
    (destination / "guest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    return manifest


def main() -> int:
    parser = argparse.ArgumentParser(description="Build the crash qualification guest.")
    parser.add_argument("--output", type=Path, default=ROOT / "target/durability/guest")
    parser.add_argument("--cargo-messages", type=Path,
                        help="JSON messages from an existing Cargo test build")
    parser.add_argument("--kernel", type=Path, help="kernel image named vmlinuz-RELEASE")
    args = parser.parse_args()
    try:
        manifest = build(args.output, args.cargo_messages, args.kernel)
    except PrerequisiteError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    print(json.dumps(manifest, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
