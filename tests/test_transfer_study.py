from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
from collections import namedtuple
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "research/benchmarks"))

from transfer_study import cli, corpus, custody, runner
from transfer_study.cli import main
from transfer_study.custody import StudyError, digest, read_journal
from transfer_study.historical import replay
from transfer_study.measure import Command, Meter
from transfer_study.summary import classify, summarize_runs
from transfer_study.trees import VerificationError, content_digest, manifest, verify
from transfer_study.verdict import THRESHOLDS, compare

TALOS = Path(sys.prefix) / "bin/talos"
HISTORICAL = os.environ.get("TRANSFER_ORIGINAL_JSON")
SECOND = 1_000_000_000
Smoke = namedtuple("Smoke", "base prepared code run summary records")
needs_git = pytest.mark.skipif(shutil.which("git") is None, reason="needs git")
needs_history = pytest.mark.skipif(not HISTORICAL, reason="needs TRANSFER_ORIGINAL_JSON")


def execute(base: Path, prepared: Path, *options: str) -> int:
    roots = ["--work", str(base / "work"), "--results", str(base / "results")]
    limits = ["--cache", "warm", "--timeout", "60"]
    return main(["run", "--prepared", str(prepared), *roots, *limits, *options])


def prepare_fixture(base: Path, name: str = "smoke") -> Path:
    assert main(["prepare", name, "--inputs", str(base / "inputs")]) == 0
    return next((base / "inputs").glob(f"{name}-*"))


def report(output: Path, *args, code: int = 0) -> dict:
    assert main([*map(str, args), "--output", str(output)]) == code
    return json.loads(output.read_text())


def refused(error, match, action, *args, **options) -> None:
    with pytest.raises(error, match=match):
        action(*args, **options)


@pytest.fixture(scope="module")
def smoke(tmp_path_factory):
    if shutil.which("git-lfs") is None or not TALOS.exists():
        pytest.skip("the complete smoke needs git-lfs and the Talos executable")
    base = tmp_path_factory.mktemp("transfer-study")
    prepared = prepare_fixture(base)
    arms = ["--arm", "git=git", "--arm", "lfs=git-lfs", "--arm", f"talos=talos:{TALOS}"]
    units = ["--units", "workflow", "--units", "startup", "--units", "locks"]
    code = execute(base, prepared, *arms, *units, "--transport", "fs", "--transport", "http")
    run = next((base / "results").iterdir())
    output = base / "summary.json"
    main(["summarize", str(run), "--output", str(output)])
    records = read_journal(run / "raw.jsonl")
    return Smoke(base, prepared, code, run, json.loads(output.read_text()), records)


def test_smoke_completes_and_verifies_every_workflow(smoke):
    problems = [r for r in smoke.records if r["type"] == "unit_end" and r["problems"]]
    assert (smoke.code, problems) == (0, [])
    assert smoke.summary["totals"]["invalid"] == 0
    assert main(["verify", str(smoke.run), "--prepared", str(smoke.prepared)]) == 0
    assert not list((smoke.base / "work").iterdir())
    seen = {}
    for row in smoke.summary["ops"]:
        if row["valid"]:
            seen.setdefault((row["arm"], row["transport"]), set()).add(row["op"])
    shared = {"push.initial", "push.branch", "push.incremental", "clone.default", "fetch.noop"}
    shared |= {"pull.incremental", "switch.first", "switch.back", "clone.full_history"}
    shared |= {"edit.status", "edit.add", "edit.commit", "edit.push"}
    subset = {"clone.shallow", "clone.partial", "partial.materialize"}
    local = {"ingest.add", "ingest.commit", "ingest.merge", "status.clean", "log.full"}
    local |= {"diff.first_last", "gc", "fsck", "startup.version", "startup.status"}
    for arm in ("git", "lfs", "talos"):
        assert seen[arm, None] == local
        assert seen[arm, "fs"] == shared | subset
        assert seen[arm, "http"] >= shared
    assert seen["lfs", "http"] >= subset | {"lock.push_verified", "lock.allowed_push"}
    assert seen["talos", "http"] >= {"lock.acquire", "lock.push_default", "lock.allowed_push"}


def test_hosted_operations_carry_correlated_evidence(smoke):
    ops = [r for r in smoke.records if r["type"] == "op" and r["transport"] == "http"]
    clone = next(r for r in ops if (r["arm"], r["op"]) == ("talos", "clone.default"))
    size = clone["verified"]["bytes"]
    assert clone["wire"]["connections"] >= 1 and clone["wire"]["open_after"] == 0
    assert clone["wire"]["server_to_client_bytes"] > size // 2
    assert clone["requests"]["total"] == sum(clone["requests"]["routes"].values()) > 10
    assert not any("health" in route for route in clone["requests"]["routes"])
    assert clone["server"]["peak_rss_bytes"] > 0
    commit = next(r for r in ops if (r["arm"], r["op"]) == ("talos", "edit.commit"))
    assert commit["requests"]["total"] == commit["wire"]["connections"] == 0
    skipped = {r["op"]: r["capability"] for r in ops if "skipped" in r and r["arm"] == "talos"}
    if skipped:
        assert skipped.keys() == {"clone.shallow", "clone.partial", "partial.materialize"}
        assert all(e["requires"] not in e["advertised"] for e in skipped.values())
    rejected = {(r["arm"], r["op"]) for r in ops if r.get("outcome") == "rejected"}
    assert rejected == {("talos", "lock.push_default"), ("lfs", "lock.push_verified")}
    controls = next(r for r in smoke.records if r["type"] == "controls")
    assert controls["launcher_rss_floor_bytes"] < 40 << 20


def test_one_smoke_trial_never_supports_a_speed_claim(smoke, tmp_path):
    output = tmp_path / "comparison.json"
    command = ["compare", str(smoke.run), "--candidate", "talos", "--baseline", "lfs"]
    cells = report(output, *command)["cells"]
    assert {c["label"] for c in cells} <= {"unmeasured", "unsupported", "different_contract"}
    full = next(c for c in cells if (c["transport"], c["op"]) == ("http", "clone.full_history"))
    assert full["label"] == "unmeasured" and full["median_ratio"] > 0
    default = next(c for c in cells if (c["transport"], c["op"]) == ("http", "clone.default"))
    assert default["label"] == "different_contract"
    assert main([*command, "--output", str(output)]) == 2


@pytest.mark.parametrize("name", ["raw.jsonl", "manifest.json", "workflow-talos-t1-server.log"])
def test_sealed_evidence_rejects_edits(smoke, tmp_path, name):
    copy = tmp_path / smoke.run.name
    shutil.copytree(smoke.run, copy)
    target = copy / name
    target.chmod(0o600)
    target.write_bytes(target.read_bytes().replace(b"1", b"2", 1))
    assert main(["verify", str(copy)]) == 2


def study(run="r1", session="a", trials=5, ratio=1.0, base=2.0, change=lambda _: {}, **plan):
    same = {key: "same" for key in ("harness", "transports", "host")}
    same |= {"dataset": {"name": "d", "inputs_digest": "inputs"}, "thresholds": THRESHOLDS}
    same |= {"builds": {name: {"digest": name} for name in ("new", "old")}}
    limits = {"timeout_s": 60, "cache": "warm", "wire": "relay"}
    shape = {"kinds": ["workflow"], "trials": trials, "session": session, "seed": 7}
    plan = {**same, **shape, "limits": limits, **plan}
    records, units = [], []
    for trial in range(1, trials + 1):
        scale = ratio[(trial - 1) % len(ratio)] if isinstance(ratio, list) else ratio
        for arm, wall in (("new", base * scale), ("old", base)):
            unit, start = f"{arm}-{trial}", trial * 1000 * SECOND
            end = start + round(wall * SECOND)
            step = {"started_ns": start, "ended_ns": end, "wall_s": (end - start) / 1e9}
            identity = {"arm": arm, "trial": trial, "kind": "workflow"}
            tag = {"unit": unit, "system": arm, "dataset": "d", **identity}
            begin = {"type": "unit_start", **tag, "monotonic_ns": start - 1}
            op = {"type": "op", **tag, "op": "switch.back", "transport": "fs", "revision": 2}
            op |= {"limits": digest(plan["limits"]), "inputs": "inputs", "build": arm, "sample": 1}
            op |= {"ok": True, "category": "ok", "verified": {"files": 1}, "steps": [step], **step}
            op |= change(op)
            guard = {"type": "guard", **tag, "ok": True, "inputs_digest": "inputs"}
            done = {"type": "unit_end", **tag, "status": "complete", "problems": []}
            records += [begin, op, guard, {**done, "monotonic_ns": end + 1}]
            units.append({"id": unit, **identity})
    plan["schedule"] = units
    return {"run_id": run, "plan_digest": digest(plan), "created": 0, "plan": plan}, records


def sessions(**options):
    return [study(name, name, ratio=0.5, **options) for name in ("a", "b")]


def verdict(*runs):
    return compare(list(runs), "new", "old", 1)["cells"][0]


BAD_EVIDENCE = {
    "unverified_restore": {"verified": None},
    "timeout": {"ok": False, "category": "timeout"},
    "wrong_limits": {"limits": digest({"timeout_s": 600})},
    "wrong_inputs": {"inputs": "changed"},
    "wrong_build": {"build": "other"},
    "bad_time": {"ended_ns": 5},
    "missing_accounting": {"transport": "http"},
    "unconfirmed_publication": {"op": "push.initial"},
}


@pytest.mark.parametrize("reason", BAD_EVIDENCE)
def test_defective_operations_never_count_as_successes(reason):
    plan, records = study()
    records[1].update(BAD_EVIDENCE[reason])
    assert reason in classify(plan, records)[0]["invalid"]
    summary = summarize_runs([(plan, records)])
    assert (summary["totals"]["valid"], summary["totals"]["invalid"]) == (9, 1)
    cell = next(c for c in compare([(plan, records)], "new", "old", 1)["cells"] if "side" in c)
    assert (cell["label"], cell["side"]) == ("invalid", "candidate")


def test_duplicates_changed_inputs_and_lost_units_are_invalid():
    plan, records = study()
    assert classify(plan, [*records, records[1]])[0]["invalid"] == ["duplicate_attempt"]
    changed = [dict(r) for r in records]
    changed[2]["ok"] = False
    assert classify(plan, changed)[0]["invalid"] == ["unproven_inputs"]
    changed[2].update(ok=True, inputs_digest="other")
    assert classify(plan, changed)[0]["invalid"] == ["unproven_inputs"]
    lost = [r for r in records if r is not records[3]]
    assert classify(plan, lost)[0]["invalid"] == ["bad_time"]
    assert [u["id"] for u in summarize_runs([(plan, lost)])["missing_units"]] == ["new-1"]
    assert verdict((plan, records[4:]))["label"] == "unmeasured"


@pytest.mark.parametrize(
    ("ratio", "label", "material"),
    [
        (0.5, "faster", True),
        (0.95, "faster", False),
        (1.0, "at_least_as_fast", False),
        (1.03, "competitive", False),
        (1.5, "behind", False),
        ([0.8, 1.3], "inconclusive", False),
    ],
)
def test_verdicts_follow_the_frozen_thresholds(ratio, label, material):
    cell = verdict(study("r1", "a", ratio=ratio), study("r2", "b", ratio=ratio))
    assert (cell["label"], cell["material"], cell["pairs"]) == (label, material, 10)


def test_claims_need_enough_sessions_pairs_and_equal_work():
    assert verdict(study(trials=20, ratio=0.5))["label"] == "unmeasured"
    assert verdict(*sessions(base=0.2))["label"] == "unmeasured"
    work = [{"commits": 1, "payloads": "tip"}, {"commits": 11, "payloads": "all_history"}]
    for period in (1, 2):

        def contract(record, period=period):
            return {"contract": work[(record["arm"] == "old") ^ (record["trial"] % period)]}

        cell = verdict(*sessions(trials=6, change=contract))
        assert cell["label"] == "different_contract" and "median_ratio" not in cell
    assert cell["contracts"]["candidate"] == cell["contracts"]["baseline"]


def test_schedule_holes_and_failed_units_never_support_a_claim():
    assert verdict(*sessions(trials=6))["label"] == "faster"
    for kept in ((), ("unit_start", "guard", "unit_end")):
        runs = sessions(trials=6)
        for _, records in runs:
            records[:] = [r for r in records if r["trial"] != 6 or r["type"] in kept]
        cell = verdict(*runs)
        assert cell["label"] == "unmeasured" and "median_ratio" not in cell
    runs = sessions()
    runs[0][1][3].update(status="failed", problems=["http: broken"])
    assert verdict(*runs)["reasons"] == ["unit_failed"]
    assert summarize_runs(runs)["totals"]["valid"] == 20
    assert verdict(*sessions(change=lambda _: {"kind": "locks"}))["reasons"] == ["unplanned_unit"]
    runs[0][0]["plan"]["schedule"].pop()
    refused(StudyError, "every planned trial", verdict, *runs)


@pytest.mark.parametrize("state", ["complete", "blocked", "failed", "interrupted", "missing"])
def test_summarize_fails_unless_every_unit_completes(tmp_path, monkeypatch, capsys, state):
    plan, records = study()
    records[:4] = [] if state == "missing" else [records[0], {**records[3], "status": state}]
    monkeypatch.setattr(cli, "load_run", lambda _: (plan, records))
    code = int(state != "complete")
    result = report(tmp_path / "summary.json", "summarize", "run", code=code)
    assert json.loads(capsys.readouterr().out)["incomplete_units"] == code
    assert {unit["status"] for unit in result["units"]} == {"complete", state} - {"missing"}


@pytest.mark.parametrize(
    ("op", "transport", "old", "label", "measured"),
    [
        ("fetch.noop", "fs", "git", "different_contract", False),
        ("fetch.noop", "fs", "talos", "unmeasured", False),
        ("ingest.add", None, "git-lfs", "unmeasured", False),
        ("startup.version", None, "git-lfs", "faster", True),
        ("switch.back", "http", "git-lfs", "unmeasured", True),
        ("pull.incremental", "fs", "git-lfs", "unmeasured", False),
    ],
)
def test_only_known_equal_work_earns_a_ratio(op, transport, old, label, measured):
    fields = {"op": op, "transport": transport, "requests": {"total": 1}, "server": {}}
    fields["wire"] = {"relay_errors": 0, "open_after": 0}
    systems = {"new": "talos", "old": old}
    runs = sessions(change=lambda r: {**fields, "system": systems[r["arm"]]})
    runs[0][1].append({"type": "note", "about": "hard_links", "arm": "old", "shared_files": 3})
    cell = verdict(*runs)
    assert (cell["label"], "median_ratio" in cell) == (label, measured)
    assert any("hard links" in text for text in cell["disclosures"]) == op.startswith("pull.")


def test_nested_step_times_must_fit_the_operation():
    plan, records = study()
    first = {"started_ns": 1000 * SECOND, "ended_ns": 1001 * SECOND, "wall_s": 1.0}
    last = {"started_ns": 1001 * SECOND, "ended_ns": 1002 * SECOND, "wall_s": 1.0}
    early = {"started_ns": 5, "ended_ns": 5 + SECOND}
    late = {"started_ns": 9000 * SECOND, "ended_ns": 9001 * SECOND}
    missing, negative = {"started_ns": None}, {"ended_ns": 1000 * SECOND, "wall_s": -1.0}
    records[1]["steps"] = [first, last]
    assert classify(plan, records)[0]["invalid"] == []
    for change in (early, late, missing, negative, {"wall_s": None}, {"wall_s": 0.5}):
        records[1]["steps"] = [first, {**last, **change}]
        assert classify(plan, records)[0]["invalid"] == ["bad_time"], change


def test_incomparable_runs_are_refused():
    first, limits = study(), {"timeout_s": 5, "cache": "evicted", "wire": "relay"}
    rules = {**THRESHOLDS, "competitive_upper": 2}
    plans = ({"limits": limits}, {"thresholds": rules}, {"builds": {"new": {"digest": "rebuilt"}}})
    for pool in (summarize_runs, lambda runs: verdict(*runs)):
        refused(StudyError, "twice", pool, [first, study()])
        for plan in plans:
            other = study("r2", "b", **plan)
            refused(StudyError, "not comparable|different thresholds", pool, [first, other])


def test_roots_and_cleanup_stay_inside_the_run(tmp_path):
    a, b = tmp_path / "a", tmp_path / "b"
    a.mkdir()
    (tmp_path / "link").symlink_to(a)
    for roots in ({"x": a, "y": a / "z"}, {"x": tmp_path / "link"}, {"x": ROOT / "new"}):
        refused(StudyError, None, custody.separate_roots, roots, {"source tree": ROOT})
    workspace = custody.Workspace(b, "run")
    workspace.create()
    foreign = workspace.root / "foreign"
    foreign.mkdir()
    refused(StudyError, "not created by this run", workspace.remove, foreign)
    refused(StudyError, None, workspace.remove, a)
    assert foreign.exists() and a.exists()


def test_journal_detects_reordering_and_truncation(tmp_path):
    path = tmp_path / "raw.jsonl"
    journal = custody.Journal(path, "run")
    for value in range(3):
        journal.append({"type": "note", "value": value})
    lines = path.read_bytes().splitlines(keepends=True)
    for damaged in (lines[::-1], lines[1:], [*lines, lines[2]], [*lines[:2], lines[2][:-4]]):
        path.write_bytes(b"".join(damaged))
        refused(StudyError, None, read_journal, path)


def test_verification_checks_paths_bytes_modes_and_links(tmp_path):
    root = tmp_path / "tree"
    root.mkdir()
    (root / "a.bin").write_bytes(b"x" * 100)
    (root / "b.txt").write_text("text\n")
    expected = manifest(root)
    assert verify(root, expected)["files"] == 2
    (root / "b.txt").chmod(0o755)
    refused(VerificationError, "mode", verify, root, expected)
    (root / "b.txt").chmod(0o644)
    pointer = f"oid sha256:{expected['a.bin']['sha256']}\nsize 100\n"
    pointer = f"version https://git-lfs.github.com/spec/v1\n{pointer}"
    for text, options in ((pointer, {}), (pointer.replace("100", "101"), {"pointers": True})):
        (root / "a.bin").write_text(text)
        refused(VerificationError, None, verify, root, expected, subset=["b.txt"], **options)
    (root / "a.bin").write_text(pointer)
    assert verify(root, expected, subset=["b.txt"], pointers=True)["pointers"] == 1
    expected["a.bin"]["mode"] = "100755"
    refused(VerificationError, "mode", verify, root, expected, subset=["b.txt"], pointers=True)
    (root / "a.bin").unlink()
    refused(VerificationError, "missing", verify, root, expected)
    (root / "a.bin").symlink_to(root / "b.txt")
    refused(VerificationError, "regular", verify, root, expected)


@pytest.mark.parametrize("unsafe", ["../escape", "/absolute", "a/../../escape"])
def test_prepared_manifests_with_unsafe_paths_are_refused(tmp_path, unsafe):
    path = prepare_fixture(tmp_path) / "prepared.json"
    prepared = json.loads(path.read_text())
    del prepared["inputs_digest"]
    revision = prepared["revisions"][0]
    files = revision["files"]
    files[unsafe] = next(iter(files.values()))
    revision.update(manifest_sha256=content_digest(files), tree_sha256=digest(files))
    path.chmod(0o600)
    path.write_text(json.dumps({**prepared, "inputs_digest": digest(prepared)}))
    assert main(["verify", "--prepared", str(path.parent)]) == 2


def test_meter_records_failures_timeouts_background_work_and_memory(tmp_path):
    meter = Meter(tmp_path, cache="warm", timeout=1.0)
    env = {"PATH": os.environ["PATH"]}

    def measure(script: str) -> dict:
        return meter.measure([Command(["sh", "-c", script], tmp_path, env)])

    failed = measure("echo boom >&2; exit 3")
    assert (failed["ok"], failed["category"]) == (False, "nonzero") and "boom" in failed["error"]
    assert measure("sleep 30")["category"] == "timeout"
    detached = measure("setsid sleep 30 & echo $!")
    assert detached["category"] == "background"
    assert not Path("/proc", detached["stdout"].strip()).exists()
    missing = meter.measure([Command(["/no/such/tool"], tmp_path, env)])
    assert missing["steps"][0]["exit_code"] == 127
    allocate = f"{sys.executable} -S -c \"len(b'x' * (96 << 20))\""
    assert measure(allocate)["max_rss_bytes"] > 90 << 20
    assert measure("true")["max_rss_bytes"] < 40 << 20


def test_corpus_pins_and_drivaer_headroom():
    pins = corpus.load_pins()
    counts = {name: len(spec["revisions"]) for name, spec in pins.items()}
    assert counts["formula-history"] == 11 and counts["ahmedml"] == counts["drivaer"] == 2
    assert (counts["starccm-grid"], counts["starccm-depth"]) == (3, 4)
    revisions = []
    for spec in (spec for spec in pins.values() if spec["kind"] == "files"):
        data = corpus.attributes(spec)
        attrs = {"bytes": len(data), "sha256": corpus.hashlib.sha256(data).hexdigest()}
        for revision in spec["revisions"]:
            files = {**revision["files"], corpus.ATTRIBUTES: attrs}
            assert content_digest(files) == revision["manifest_sha256"]
            entries = {path: {**entry, "mode": "100644"} for path, entry in files.items()}
            revisions.append({"files": entries})
    assert pins["drivaer"]["revisions"][1]["manifest_sha256"].startswith("9e8f16c067d52da1")
    drivaer = {"label": "corpus", "revisions": revisions[-2:]}
    assert runner.headroom(drivaer, copied=False)["needed_bytes"] > 55 * 10**9


@needs_git
def test_pinned_git_history_is_filtered_verified_and_left_alone(tmp_path, monkeypatch):
    root, source, inputs = (tmp_path / name for name in ("corpus", "corpus/source", "inputs"))
    (source / "nested").mkdir(parents=True)

    def git(*args):
        identity = ["-c", "user.name=n", "-c", "user.email=e@example.invalid"]
        command = ["git", "-C", source, *identity, *args]
        return subprocess.run(command, check=True, capture_output=True, text=True).stdout.strip()

    def commit():
        git("add", "-A", "--force")
        git("commit", "-q", "-m", "revision")
        return {"commit": git("rev-parse", "HEAD")}

    git("init", "-q")
    (source / "nested/.gitattributes").write_text("*.PRT -text\n")
    (source / "part.PRT").write_bytes(b"solid" * 1000)
    tool = source / "tool.sh"
    tool.write_text("#!/bin/sh\n")
    tool.chmod(0o755)
    first = commit()
    spec = {"kind": "git-history", "source": "source", "drop": [".gitattributes"]}
    spec |= {"lfs_extensions": ["prt"], "revisions": [first]}
    monkeypatch.setattr(corpus, "load_pins", lambda: {"history": spec})
    before = manifest(source)
    path = corpus.prepare(inputs, "history", root)
    prepared = corpus.load_prepared(path)
    files = prepared["revisions"][0]["files"]
    assert files.keys() == {".gitattributes", "part.PRT", "tool.sh"}
    assert files["tool.sh"]["mode"] == "100755"
    assert prepared["exclusions"]["dropped"] == ["nested/.gitattributes"]
    assert manifest(source) == before
    blob = next((path / "blobs").glob("*.x"))
    blob.chmod(0o700)
    blob.write_text("edited")
    assert main(["verify", "--prepared", str(path)]) == 2
    spec["revisions"] = [{**first, "manifest_sha256": "0" * 64}]
    refused(StudyError, "differs from its pin", corpus.prepare, inputs, "history", root)
    (source / ".gitignore").write_text("*.sh\n")
    tool.write_text("#!/bin/sh\nexit 0\n")
    second = commit()
    tool.unlink()
    third = commit()
    tool.write_text("#!/bin/sh\n")
    for hidden in ([second], [first, second, third, commit()]):
        spec["revisions"] = hidden
        refused(StudyError, "hide newly tracked paths", corpus.prepare, inputs, "history", root)
    assert [item.name for item in inputs.iterdir()] == [path.name]
    spec["revisions"] = [first, second]
    path = corpus.prepare(inputs, "history", root)
    kept = [item["files"]["tool.sh"] for item in corpus.load_prepared(path)["revisions"]]
    assert kept[0]["sha256"] != kept[1]["sha256"]
    assert {entry["mode"] for entry in kept} == {"100755"}


@needs_git
def test_resume_keeps_interrupted_units_and_refuses_a_changed_plan(tmp_path, monkeypatch):
    prepared, real = prepare_fixture(tmp_path), runner._execute

    def crash(context, spec, work):
        if spec["trial"] == 1:
            context.workspace.unit(spec["id"])
            context.journal.append({"type": "unit_start", "unit": spec["id"], **spec})
            raise KeyboardInterrupt
        real(context, spec, work)

    monkeypatch.setattr(runner, "_execute", crash)
    options = ["--arm", "git=git", "--units", "startup"]
    refused(KeyboardInterrupt, None, execute, tmp_path, prepared, *options, "--trials", "2")
    run = next((tmp_path / "results").iterdir())
    assert main(["verify", str(run)]) == 2
    outside = shutil.copytree(run, tmp_path / "outside" / run.name)
    resume = ["--resume", run.name]
    assert execute(tmp_path, prepared, *options, "--trials", "3", *resume) == 2
    assert execute(tmp_path, prepared, "--arm", "git=git", "--trials", "2", *resume) == 2
    with custody.single_writer(run):
        assert execute(tmp_path, prepared, *options, "--trials", "2", *resume) == 2
    assert execute(tmp_path, prepared, *options, "--trials", "2", *resume) == 1
    ended = [r for r in read_journal(run / "raw.jsonl") if r["type"] == "unit_end"]
    assert [r["status"] for r in ended] == ["interrupted", "complete"]
    assert execute(tmp_path, prepared, *options, "--trials", "2", *resume) == 2
    assert main(["verify", str(run)]) == 1
    for name in (str(outside), f"../outside/{run.name}"):
        assert execute(tmp_path, prepared, *options, "--trials", "2", "--resume", name) == 2


@needs_git
def test_blocked_preflight_is_recorded_as_a_failed_trial(tmp_path, monkeypatch):
    prepared = prepare_fixture(tmp_path)
    monkeypatch.setitem(runner.MARGIN, "fixture", 1 << 60)
    assert execute(tmp_path, prepared, "--arm", "git=git") == 3
    run = next((tmp_path / "results").iterdir())
    end = read_journal(run / "raw.jsonl")[-1]
    assert end["status"] == "blocked" and "insufficient disk" in end["problems"][0]
    assert main(["verify", str(run)]) == 1
    summary = report(tmp_path / "summary.json", "summarize", run, code=1)
    assert [unit["problems"] for unit in summary["units"]] == [end["problems"]]


def test_medium_fixture_is_reproducible_and_leaves_no_large_files(tmp_path):
    digests = set()
    for attempt in ("one", "two"):
        path = prepare_fixture(tmp_path / attempt, "medium")
        assert main(["verify", "--prepared", str(path)]) == 0
        prepared = corpus.load_prepared(path)
        digests.add(prepared["inputs_digest"])
        shutil.rmtree(path.parent)
    assert len(digests) == 1
    first = prepared["revisions"][0]["files"]
    assert len(first) > 400 and first["models/a.bin"]["bytes"] == 24 << 20
    assert runner.headroom(prepared, copied=False)["needed_bytes"] > 400 << 20


@needs_git
def test_direct_transport_with_an_evicted_cache_omits_wire_counters(tmp_path):
    prepared = prepare_fixture(tmp_path)
    options = ["--arm", "git=git", "--transport", "http", "--wire", "direct"]
    assert execute(tmp_path, prepared, *options, "--cache", "evicted") == 0
    run = next((tmp_path / "results").iterdir())
    records = read_journal(run / "raw.jsonl")
    hosted = [r for r in records if r["type"] == "op" and r["transport"] == "http"]
    clone = next(r for r in hosted if r["op"] == "clone.default")
    assert clone["requests"]["total"] > 0 and clone["verified"]
    assert all(r["wire"] is None for r in hosted if "skipped" not in r)
    assert main(["verify", str(run)]) == 0


@needs_git
@pytest.mark.skipif(shutil.which("git-lfs") is None, reason="needs git-lfs")
def test_real_sessions_pair_across_runs(tmp_path):
    prepared, output = prepare_fixture(tmp_path), tmp_path / "comparison.json"
    options = ["--arm", "git=git", "--arm", "lfs=git-lfs", "--units", "startup"]
    for session in ("a", "b"):
        assert execute(tmp_path, prepared, *options, "--session", session) == 0
    runs = sorted((tmp_path / "results").iterdir())
    arms = ["--candidate", "lfs", "--baseline", "git"]
    cells = report(output, "compare", *runs, *arms)["cells"]
    assert {c["op"] for c in cells} == {"startup.version", "startup.status"}
    assert {c["label"] for c in cells} == {"unmeasured"}
    assert {(c["pairs"], c["sessions"], c["processes_per_block"]) for c in cells} == {(2, 2, 10)}


@needs_history
def test_historical_result_replays_exactly(tmp_path):
    result = report(tmp_path / "historical.json", "summarize", "--historical", HISTORICAL)
    assert (result["reconciliation"], result["usable_as_contender"]) == ([], False)
    assert result["headline"] == {
        "timed_pairs": 155,
        "git_lfs_lower_median": 147,
        "restores_attempted": 525,
        "restores_verified": 525,
        "restores_verified_by_system": {"git": 184, "git-lfs": 184, "talos": 157},
    }
    (failure,) = result["failures"]
    assert (failure["dataset"], failure["system"], failure["op"]) == ("drivaer", "talos", "fsck")
    assert "No space left on device" in failure["errors"][0]
    gaps = [r for r in result["unsupported"] if (r["system"], r["transport"]) == ("talos", "http")]
    assert len(gaps) == 10 and {r["op"] for r in gaps} == {"clone.shallow", "clone.partial"}


@needs_history
def test_historical_replay_notices_lost_and_repeated_evidence(tmp_path):
    source = json.loads(Path(HISTORICAL).read_text())
    clone = next(r for r in source["records"] if r["op"] == "clone.default")
    clone.pop("verified")
    source["records"].append(next(r for r in source["records"] if r["op"] == "gc"))
    damaged = tmp_path / "damaged.json"
    damaged.write_text(json.dumps(source))
    result = report(tmp_path / "result.json", "summarize", "--historical", damaged, code=1)
    causes = {cause for row in result["failures"] for cause in row["invalid_reasons"]}
    assert causes == {"nonzero", "unverified_restore", "duplicate_attempt"}
    assert result["headline"]["restores_verified"] == 524
    restores = (r for r in source["records"] if r["op"] == "clone.default" and r.get("verified"))
    source["records"].append(next(restores))
    damaged.write_text(json.dumps(source))
    headline = replay(damaged)["headline"]
    assert (headline["restores_attempted"], headline["restores_verified"]) == (526, 523)
