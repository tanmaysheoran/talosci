"""Pluggable Remote Sync drivers (`LocalFsRemote` in Rust + AWS SigV4 S3/R2/MinIO in Python)."""

from talos_ci.remote.hydrate import fetch_hydration_chunks
from talos_ci.remote.s3 import (
    S3SigV4Backend,
    clone_remote,
    fetch_remote,
    pull_remote,
    push_remote,
    sign_aws_v4,
)

__all__ = [
    "S3SigV4Backend",
    "clone_remote",
    "fetch_hydration_chunks",
    "fetch_remote",
    "pull_remote",
    "push_remote",
    "sign_aws_v4",
]
