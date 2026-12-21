"""Compatibility exports for the S3 adapter and remote transfer functions."""

from talos_ci.remote.s3_backend import S3SigV4Backend, parse_s3_url, sign_aws_v4
from talos_ci.remote.sync import (
    clone_remote,
    default_clone_dest,
    fetch_remote,
    native_file_backend,
    pull_remote,
    push_remote,
)

__all__ = [
    "S3SigV4Backend",
    "clone_remote",
    "default_clone_dest",
    "fetch_remote",
    "native_file_backend",
    "parse_s3_url",
    "pull_remote",
    "push_remote",
    "sign_aws_v4",
]
