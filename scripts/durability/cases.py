from __future__ import annotations

from dataclasses import dataclass

SCHEMA_VERSION = 1
FILESYSTEMS = ("ext4", "xfs")
TEST_NAME = "repo::tests::durability_guest::crash_guest"
BRANCH_REF = "refs/heads/team/wing"
TRACKING_REF = "refs/remotes/origin/team/wing"
CONTROLS = (
    "completed_operation",
    "missing_event",
    "wrong_filesystem",
    "zero_selected_tests",
    "mismatched_uuid",
    "reused_boot_id",
    "early_exit",
    "corrupt_expected_output",
    "absent_case_record",
    "dangling_reference",
)


@dataclass(frozen=True)
class Case:
    id: str
    checkpoint: str
    site: str = "local"
    repository: str = "work"
    selected: str = "HEAD"
    tips: str = "old"
    acknowledged: bool = False
    repetitions: int = 1
    fresh_shard: bool | None = None


CASES = {
    case.id: case
    for case in (
        Case("C01", "shard_created", fresh_shard=True),
        Case("C02", "chunk_file_synced", fresh_shard=True),
        Case("C03", "chunk_installed_new_shard", repetitions=3, fresh_shard=True),
        Case("C04", "chunk_installed_old_shard", fresh_shard=False),
        Case("C05", "leaf_synced", fresh_shard=True),
        Case("C06", "chunk_put_returned", acknowledged=True),
        Case("C07", "layout_installed", fresh_shard=True),
        Case("C08", "replacement_returned", acknowledged=True),
        Case("C09", "add_returned", acknowledged=True, fresh_shard=True),
        Case("C10", "tree_installed", site="staged"),
        Case("C11", "snapshot_installed", site="staged"),
        Case("C12", "workspace_marked", site="staged"),
        Case("C13", "sqlite_commit_returned", site="staged", tips="candidate", repetitions=3),
        Case("C14", "commit_returned", site="staged", tips="candidate",
             acknowledged=True, repetitions=3),
        Case("C15", "adoption_returned", acknowledged=True),
        Case("C16", "remote_blob_installed", site="ahead", selected="remote"),
        Case("C17", "displaced_recorded", site="rewritten", selected="remote"),
        Case("C18", "remote_ref_renamed", site="ahead", selected="remote",
             tips="either", repetitions=3),
        Case("C19", "push_returned", site="rewritten", selected="remote",
             tips="candidate", acknowledged=True, repetitions=3),
        Case("C20", "tag_put_returned", site="ahead", acknowledged=True),
        Case("C21", "ssh_publish_returned", site="ahead", selected="ssh",
             tips="candidate", acknowledged=True),
        Case("C22", "fetch_returned", repository="receiver", selected="tracking",
             tips="candidate", acknowledged=True),
        Case("C23", "source_publication_returned", tips="candidate", acknowledged=True),
        Case("C24", "hydration_returned", repository="partial", acknowledged=True),
        Case("C25", "page_file_synced"),
        Case("C26", "page_first_install"),
        Case("C27", "page_last_install"),
        Case("C28", "page_before_directory_sync"),
        Case("C29", "page_root_synced"),
        Case("C30", "page_returned", acknowledged=True),
        Case("C31", "page_before_index"),
        Case("C32", "page_indexed"),
        Case("C33", "page_publication_returned", tips="candidate", acknowledged=True),
        Case("C34", "acquisition_returned", repository="receiver", selected="tracking",
             tips="candidate", acknowledged=True),
    )
}
COMPLETED = Case("control-complete", "", site="staged", tips="candidate", acknowledged=True)
MISSING_EVENT = Case("control-missing-event", "never", site="staged")


def expected_cases(filesystem: str, selected: list[str] | None = None) -> list[tuple[str, int]]:
    if filesystem not in FILESYSTEMS:
        raise ValueError(f"unsupported filesystem '{filesystem}'")
    unknown = set(selected or ()) - CASES.keys()
    if unknown:
        raise ValueError(f"unknown crash case: {', '.join(sorted(unknown))}")
    return sorted(
        (case.id, repetition)
        for case in CASES.values()
        if not selected or case.id in selected
        for repetition in range(1, case.repetitions + 1)
    )


def shard_of(cases: list[tuple[str, int]], shard: int, shards: int) -> list[tuple[str, int]]:
    if not 0 < shards or not 0 <= shard < shards:
        raise ValueError(f"invalid shard {shard}/{shards}")
    return [case for position, case in enumerate(cases) if position % shards == shard]


def old_tip(case: Case, state: dict) -> str | None:
    if case.selected == "HEAD":
        return state["tip"]
    if case.selected == "remote":
        return state["refs"][TRACKING_REF]
    return None


def candidate_tip(case: Case, manifest: dict, checkpoint: dict) -> str | None:
    if case.id == "C33":
        return manifest["ahead"]["work"]["state"]["tip"]
    baseline = manifest[case.site][case.repository]
    if case.selected in {"remote", "ssh"}:
        return baseline["state"]["tip"]
    if case.selected == "tracking":
        return baseline["source_tip"]
    for source in (checkpoint.get("output"), checkpoint.get("candidate")):
        if isinstance(source, dict) and source.get("candidate"):
            return source["candidate"]
    return None


def allowed_tips(case: Case, old: str | None, candidate: str | None) -> list[str | None]:
    return {"old": [old], "candidate": [candidate], "either": [old, candidate]}[case.tips]


REPLAY_CASES = frozenset({
    "C01", "C02", "C03", "C04", "C05", "C07", "C10", "C11", "C12", "C16", "C17", "C18",
    "C25", "C26", "C27", "C28", "C29", "C30", "C31", "C32",
})


def judge(record: dict, environment: dict) -> list[str]:
    problems: list[str] = []

    def require(condition: bool, problem: str) -> None:
        if not condition:
            problems.append(problem)

    case = CASES.get(record.get("case_id"))
    if case is None:
        return [f"unknown case '{record.get('case_id')}'"]
    require(record.get("schema_version") == SCHEMA_VERSION, "unsupported record schema")
    for field in ("revision", "source_digest", "filesystem", "filesystem_uuid", "guest_kernel",
                  "qemu_version", "accelerator", "cache_mode", "fixture_seed", "run_id"):
        require(
            record.get(field) is not None and record.get(field) == environment.get(field),
            f"{field} differs from the environment manifest",
        )
    require(record.get("cache_mode") == "none", "the data drive did not bypass the host cache")
    require(bool(record.get("mount_options")), "mount options were not observed")
    require(record.get("checkpoint") == case.checkpoint, "unexpected checkpoint label")
    require(record.get("checkpoint_observed") is True, "the checkpoint was not observed")
    require(record.get("guest_killed_by_controller") is True, "the guest was not killed at the cut")
    boots = record.get("exercise_boot_id"), record.get("recovery_boot_id")
    require(all(boots) and boots[0] != boots[1], "recovery did not use a new boot")
    images = record.get("stopped_image_digest"), record.get("recovery_image_digest")
    require(all(images) and images[0] == images[1], "recovery did not start from the stopped image")
    require(record.get("acknowledged") is case.acknowledged, "unexpected acknowledgement state")
    allowed = allowed_tips(case, record.get("old_tip"), record.get("candidate_tip"))
    require(record.get("allowed_tips") == allowed, "allowed tips do not follow the case definition")
    require(all(allowed), "an allowed tip was not captured")
    require(record.get("recovered_tip") in allowed, "the recovered tip is not allowed")
    require(record.get("sqlite_check") == "ok", "SQLite did not pass its checks")
    require(record.get("required_missing") == [], "required dependencies are missing")
    require(record.get("unexpected_integrity_errors") == [], "unexplained integrity errors")
    require(
        record.get("expected_deferred") == record.get("actual_deferred") is not None,
        "deferred content differs from the fixture",
    )
    require(record.get("verified_files", 0) > 0, "no recovered file was compared")
    require(record.get("verified_bytes", 0) > 0, "no recovered bytes were compared")
    replay = case.id in REPLAY_CASES
    retry = record.get("retry")
    if not isinstance(retry, dict):
        problems.append("recovery actions are missing")
    else:
        require(record.get("retried") is replay and retry.get("repeated") is replay,
                "unexpected operation replay after recovery")
        require(retry.get("collected") is (case.repository == "work"),
                "unexpected collection after recovery")
    return problems
