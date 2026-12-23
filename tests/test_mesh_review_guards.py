from pathlib import Path

import pytest
from talos_ci import TalosRepository
from test_polymesh_merge_cli import MESH_DIR, _setup_repo, _write_points


def _commit(repo, message):
    repo.add(["."])
    repo.commit(message, author="Eng")


def _fork(path: Path, *, policy="review", text=False, zones=False, timed=False):
    repo, pts, _ = _setup_repo(path, auto_merge=policy)
    mesh = path / MESH_DIR
    note = path / "note.txt"
    time_dir = path / "case/1/polyMesh"
    if timed:
        time_dir.mkdir(parents=True)
        _write_points(time_dir, pts)
    if text:
        note.write_text("original\n")
    if zones:
        (mesh / "cellZones").write_text("original\n")
    if text or timed or zones:
        _commit(repo, "Common inputs")

    repo.branch_create("side")
    repo.checkout("side")
    right = list(pts)
    right[10] = (10 + 1 / 64, 0.0, 0.0)
    _write_points(time_dir if timed else mesh, right)
    if text:
        note.write_text("theirs\n")
        (mesh / "side-only").write_text("incoming\n")
    if zones:
        (mesh / "cellZones").write_text("changed\n")
    _commit(repo, "Right")
    repo.checkout("main")
    left = list(pts)
    left[0] = (-1 / 64, 0.0, 0.0)
    _write_points(mesh, left)
    if text:
        note.write_text("ours\n")
    _commit(repo, "Left")
    return repo, mesh, pts


def test_abort_restores_markers_without_deleting_untracked_mesh_member(tmp_path):
    repo, mesh, _ = _fork(tmp_path, text=True)
    untracked = mesh / "side-only"
    untracked.write_text("personal\n")
    assert repo.merge_v2("side")["pending"]
    note = tmp_path / "note.txt"
    assert "<<<<<<<" in note.read_text()
    assert TalosRepository.open(tmp_path).finish_merge_v2(abort=True)["status"] == "aborted"
    assert note.read_text() == "ours\n"
    assert untracked.read_text() == "personal\n"
    assert not repo.status()["conflicts"]
    assert not repo.status()["staged"]


@pytest.mark.parametrize("gate", ["check_mesh", "unknown_origin", "zones", "timed"])
def test_unsupported_compositions_have_no_approvable_result(tmp_path, gate):
    repo, mesh, _ = _fork(
        tmp_path, policy="independent", zones=gate == "zones", timed=gate == "timed"
    )
    if gate == "check_mesh":
        repo.config_set("merge.mesh.require_check_mesh", "true")
    if gate == "unknown_origin":
        repo.config_set("merge.mesh.authoritative_paths", "")
        repo.config_set("merge.mesh.unknown_origin", "block")
    initial = (mesh / "points").read_bytes()
    report = repo.merge_v2("side")
    assert report["pending"]
    reasons = {
        "check_mesh": "check_mesh_required",
        "unknown_origin": "unknown_origin",
        "zones": "unknown_addressing",
        "timed": "coupled_mesh",
    }
    for group in report["mesh_merge"]["groups"]:
        assert not group.get("candidate_id")
        assert reasons[gate] in group["reason_codes"]
    with pytest.raises(RuntimeError):
        repo.finish_merge_v2()
    assert (mesh / "points").read_bytes() == initial
    repo.finish_merge_v2(abort=True)


def test_approval_and_publication_both_require_reviewed_evidence(tmp_path):
    repo, mesh, _ = _fork(tmp_path)
    review = repo.merge_v2("side")["mesh_merge"]
    cid = review["groups"][0]["candidate_id"]
    (mesh / "extra").write_text("extra")
    with pytest.raises(RuntimeError, match="pending polyMesh"):
        repo.add([MESH_DIR + "/extra"])
    for staged in (True, False):
        with pytest.raises(RuntimeError, match="pending polyMesh"):
            repo.restore([MESH_DIR + "/points"], source="side", staged=staged)
    with pytest.raises(RuntimeError, match="pending polyMesh"):
        repo.unstage([MESH_DIR + "/points"])
    evidence = next((tmp_path / ".talos/mesh-merges").rglob("ev-*.json"))
    original = evidence.read_bytes()
    evidence.unlink()
    with pytest.raises(RuntimeError, match="missing mesh merge evidence"):
        repo.accept_mesh_candidate(cid)
    evidence.write_bytes(original)
    repo.accept_mesh_candidate(cid)
    evidence.write_bytes(b"{}")
    with pytest.raises(RuntimeError, match="digest mismatch"):
        repo.finish_merge_v2()
    assert repo.resolve_rev("main") == review["ours"]
    evidence.write_bytes(original)
    assert repo.finish_merge_v2()["status"] == "merged"
    assert not evidence.exists()


def test_approval_uses_live_policy_and_retry_binds_exact_choice(tmp_path):
    repo, _, _ = _fork(tmp_path)
    review = repo.merge_v2("side")["mesh_merge"]
    generation = review["generation"]
    cid = review["groups"][0]["candidate_id"]
    other = TalosRepository.open(tmp_path)
    other.config_set("merge.mesh.auto_merge", "off")
    with pytest.raises(RuntimeError, match="policy changed"):
        repo.accept_mesh_candidate(cid)
    other.config_set("merge.mesh.auto_merge", "review")
    kwargs = {"request_id": "one", "expected_generation": generation}
    first = repo.resolve_mesh_whole_group(MESH_DIR, "theirs", **kwargs)
    assert repo.resolve_mesh_whole_group(MESH_DIR, "theirs", **kwargs) == first
    with pytest.raises(RuntimeError, match="request_id"):
        repo.resolve_mesh_whole_group(MESH_DIR, "ours", **kwargs)


def test_in_place_adoption_preserves_modes_and_rechecks_each_member(tmp_path):
    repo, mesh, pts = _fork(tmp_path)
    repo.merge_v2("side")
    _write_points(mesh, pts)
    expected = (mesh / "points").read_bytes()
    extra = mesh / "new-member"
    extra.write_bytes(b"reviewed")
    extra.chmod(0o755)
    review = repo.adopt_mesh_result(MESH_DIR)
    repo.accept_mesh_candidate(review["groups"][0]["candidate_id"])
    extra.write_bytes(b"edited")
    with pytest.raises(RuntimeError, match="local_edits"):
        repo.finish_merge_v2()
    assert extra.read_bytes() == b"edited"
    extra.write_bytes(b"reviewed")
    assert repo.finish_merge_v2()["status"] == "merged"
    assert repo.read_snapshot_file("HEAD", MESH_DIR + "/points") == expected
    assert repo.read_snapshot_file("HEAD", MESH_DIR + "/new-member") == b"reviewed"
    assert extra.stat().st_mode & 0o111


def test_recipe_dependency_change_invalidates_approval_and_export(tmp_path):
    repo, mesh, pts = _fork(tmp_path)
    (tmp_path / "settings").write_text("initial\n")
    _commit(repo, "Declare settings")
    with (tmp_path / ".talos/config.toml").open("a") as config:
        config.write(f'\n[merge.mesh.generation_recipes."{MESH_DIR}"]\n')
        config.write('profile = "test"\ninputs = ["settings"]\n')
    repo = TalosRepository.open(tmp_path)
    assert repo.merge_v2("side")["mesh_merge"]["phase"] == "needs_regeneration"
    with pytest.raises(RuntimeError, match="generated input"):
        repo.resolve_mesh_whole_group(MESH_DIR, "ours")
    _write_points(mesh, pts)
    review = repo.adopt_mesh_result(MESH_DIR)
    cid = review["groups"][0]["candidate_id"]
    approved = repo.accept_mesh_candidate(cid)
    (tmp_path / "settings").write_text("updated\n")
    repo.add(["settings"])
    pending = repo.pending_mesh_merge()
    assert pending["generation"] > approved["generation"]
    assert pending["phase"] == "needs_regeneration"
    assert not pending["groups"][0].get("candidate_id")
    with pytest.raises(RuntimeError, match="superseded"):
        repo.accept_mesh_candidate(cid)
    export = tmp_path.with_name(tmp_path.name + "-export")
    repo.export_mesh_inputs(MESH_DIR, export)
    assert (export / "settings").read_text() == "updated\n"
