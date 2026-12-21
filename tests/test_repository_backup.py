import subprocess
import tarfile
from pathlib import Path

from talos_ci import TalosRepository


def test_restore_extended_index_and_pending_replay_from_backup(tmp_path):
    project = tmp_path / "data/project"
    repo = TalosRepository.init(project)
    path = project / "file.txt"

    def save(text):
        path.write_text(text)
        repo.add(["file.txt"])
        return repo.commit(text)

    baseline = save("base")
    repo.tag_create("baseline", baseline, "Validated")
    repo.branch_create("experiment")
    incoming = save("new main")
    repo.checkout("experiment")
    local = save("trial")
    path.write_text("unfinished")
    repo.stash_push("notes")
    assert repo.cherry_pick(incoming)["status"] == "conflict"
    backup = Path(__file__).resolve().parents[1] / "scripts/backup-talos.sh"
    target = tmp_path / "archives"
    subprocess.run(["bash", backup, project.parent, target], check=True)
    restored = tmp_path / "restored"
    with tarfile.open(next(target.glob("*.tar.gz"))) as archive:
        archive.extractall(restored, filter="data")
    recovered = TalosRepository.open(restored / "project")
    assert recovered.resolve_rev("baseline") == baseline
    assert recovered.reflog("experiment") == repo.reflog("experiment")
    assert recovered.tag_list() == repo.tag_list()
    assert recovered.resume("cherry-pick", "abort")["snapshot_id"] == local
    recovered.stash_pop()
    assert (recovered.root / "file.txt").read_text() == "unfinished"
    assert recovered.audit_verify()["valid"]
