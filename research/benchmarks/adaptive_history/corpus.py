import re
import stat
import zlib
from hashlib import sha1, sha256
from pathlib import Path

from .archives import controlled, read_archive

CORPUS_SCHEMA = 1
MAX_ORIGINAL_BYTES = 100_000_000
MAX_INPUT_BYTES = 128 * 1024 * 1024
NO_OP = "byte-identical-no-op"


def plain_name(name):
    assert re.fullmatch(r"[a-zA-Z0-9_.-]+", name) and name not in (".", ".."), name
    return name


def regular_bytes(path, limit=MAX_INPUT_BYTES):
    info = path.lstat()
    assert stat.S_ISREG(info.st_mode), f"Not a regular input file: {path.name}"
    assert info.st_size <= limit, f"Input exceeds byte limit: {path.name}"
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    assert len(data) == info.st_size, f"Input size changed while reading: {path.name}"
    return data


def verify_sha(data, entry):
    assert len(data) == entry["bytes"], f"Size mismatch: {entry['file']}"
    assert sha256(data).hexdigest() == entry["sha256"], f"SHA-256 mismatch: {entry['file']}"


def original_bytes(originals, entry):
    data = regular_bytes(originals / plain_name(entry["file"]))
    verify_sha(data, entry)
    git_blob_oid = sha1(f"blob {len(data)}\0".encode() + data, usedforsecurity=False).hexdigest()
    assert git_blob_oid == entry["git_blob_oid"], f"Git blob mismatch: {entry['file']}"
    assert 7 <= len(entry["github_blob_oid_prefix"]) <= 40
    assert git_blob_oid.startswith(entry["github_blob_oid_prefix"])
    return data


def input_bytes(corpus, revision):
    data = regular_bytes(corpus / plain_name(revision["file"]))
    verify_sha(data, revision)
    return data


def prepare(sources, originals, corpus):
    pinned = [rev for source in sources for rev in source["revisions"]]
    assert sum(rev["bytes"] for rev in pinned) < MAX_ORIGINAL_BYTES
    assert len({plain_name(rev["file"]) for rev in pinned}) == len(pinned)
    corpus.mkdir(mode=0o700)
    manifest = {"schema": CORPUS_SCHEMA, "zlib": zlib.ZLIB_RUNTIME_VERSION, "models": []}
    for source in sources:
        model = plain_name(source["model"])
        suffix = Path(source["path"]).suffix
        required_parts = {
            ".FCStd": {"Document.xml", "GuiDocument.xml"},
            ".3mf": {"[Content_Types].xml", "_rels/.rels", "3D/3dmodel.model"},
        }[suffix]
        use_controlled = source["history_mode"] == "controlled"
        assert source["history_mode"] in ("controlled", "public-path-history")
        assert len(source["revisions"]) == (1 if use_controlled else 5)
        observations = []
        for rev in source["revisions"]:
            data = original_bytes(originals, rev)
            parts = read_archive(data)
            assert required_parts <= parts.keys(), f"Missing package members: {rev['file']}"
            variants = (
                controlled(data, parts)
                if use_controlled
                else [("public-path-history", data, rev["message"])]
            )
            for label, version, note in variants:
                filename = f"{model}-{len(observations) + 1}{suffix}"
                with (corpus / filename).open("xb") as stream:
                    stream.write(version)
                observations.append(
                    {
                        "label": label,
                        "notes": note,
                        "file": filename,
                        "bytes": len(version),
                        "sha256": sha256(version).hexdigest(),
                        "original_commit": rev["commit"],
                    }
                )
        assert len(observations) == 5
        assert len({obs["sha256"] for obs in observations}) == (4 if use_controlled else 5)
        manifest["models"].append(
            {
                "model": model,
                "path": f"model{suffix}",
                "revisions": observations,
            }
        )
    return manifest


def verify_inputs(corpus, manifest):
    for model in manifest["models"]:
        for revision in model["revisions"]:
            input_bytes(corpus, revision)
