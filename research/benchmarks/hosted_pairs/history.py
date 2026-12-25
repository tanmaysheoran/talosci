import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from contextlib import ExitStack
from pathlib import Path

from hosted_pairs.pairs import serving, summarize

ARMS = ("before", "after")
ACTIONS = ("push", "repeat")


class Team:
    """One server and its writers, all importing Talos from the same source folder."""

    def __init__(
        self, stack: ExitStack, root: Path, tree: Path, shape: dict, history: Path
    ) -> None:
        shutil.copytree(history, root / "writer0")
        environment = _environment(tree, root)
        info, *_ = stack.enter_context(serving(root / "server", "defaults", environment=environment))
        self.writers = []
        for number in range(shape["writers"]):
            command = [sys.executable, str(Path(__file__).with_name("writer.py")), str(root)]
            command += [str(number), json.dumps(shape), json.dumps(info)]
            writer = subprocess.Popen(
                command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=environment
            )
            stack.callback(self._stop, writer)
            self.writers.append(writer)
            self.snapshots = self._reply(writer)["snapshots"]

    @staticmethod
    def _stop(writer: subprocess.Popen) -> None:
        writer.stdin.close()
        writer.wait(60)
        writer.stdout.close()

    @staticmethod
    def _reply(writer: subprocess.Popen) -> dict:
        line = writer.stdout.readline()
        if not line:
            raise RuntimeError("A writer stopped before replying.")
        return json.loads(line)

    def ask(self, action: str) -> tuple[list[dict], float]:
        start = time.perf_counter()
        for writer in self.writers:
            writer.stdin.write(action + "\n")
            writer.stdin.flush()
        replies = [self._reply(writer) for writer in self.writers]
        return replies, (time.perf_counter() - start) * 1000


def _environment(tree: Path, root: Path) -> dict[str, str]:
    return os.environ | {
        "PYTHONPATH": str(tree.resolve()),
        "TALOS_CONFIG_DIR": str(root / "config"),
        "TALOS_TRANSFER_MODE": "batch",
    }


def compare(root: Path, trees: dict[str, Path], pairs: int, shape: dict) -> dict:
    samples = {action: {arm: [] for arm in ARMS} for action in ACTIONS}
    with ExitStack() as stack:
        history = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="hosted-seed-")))
        command = [sys.executable, str(Path(__file__).with_name("writer.py")), str(history)]
        command += ["seed", json.dumps(shape)]
        subprocess.run(command, env=_environment(trees["before"], history), check=True)
        teams = {arm: Team(stack, root / arm, trees[arm], shape, history) for arm in ARMS}
        for number in range(pairs + 1):
            counters = {}
            for arm in ARMS if number % 2 else reversed(ARMS):
                tips = [reply["tip"] for reply in teams[arm].ask("commit")[0]]
                for action in ACTIONS:
                    replies, elapsed = teams[arm].ask(action)
                    counters[arm, action] = [reply["counters"] for reply in replies]
                    print(f"pair {number} {arm} {action} {elapsed:.0f} ms", file=sys.stderr)
                    if number:
                        samples[action][arm].append(elapsed)
                _check_tips(root / arm, trees[arm], tips)
            for action in ACTIONS:
                if counters["before", action] != counters["after", action]:
                    raise RuntimeError(f"Transfer counters differ for {action}: {counters}")
        snapshots = teams["after"].snapshots
    return {"snapshots": snapshots} | {
        action: summarize(*ARMS, samples[action]) for action in ACTIONS
    }


def _check_tips(root: Path, tree: Path, tips: list[str]) -> None:
    script = (
        "import sys; from talos_ci import TalosRepository; repo = TalosRepository.open(sys.argv[1]);"
        "print(*(repo.get_ref(f'refs/heads/writer/{n}') for n in range(int(sys.argv[2]))))"
    )
    command = [sys.executable, "-c", script, str(root / "server/data/repos/wing"), str(len(tips))]
    environment = os.environ | {"PYTHONPATH": str(tree.resolve())}
    shown = subprocess.run(command, env=environment, check=True, capture_output=True, text=True)
    if shown.stdout.split() != tips:
        raise RuntimeError("The server does not name the pushed snapshots.")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="hosted_pairs.history")
    for arm in ARMS:
        parser.add_argument(f"--{arm}", type=Path, required=True, help="Folder holding talos_ci")
    parser.add_argument("--root", type=Path, required=True, help="Existing directory to measure on")
    for name, default in {
        "pairs": 20, "commits": 120, "branches": 4, "files": 64, "size": 4096, "writers": 1,
    }.items():
        parser.add_argument(f"--{name}", type=int, default=default)
    options = vars(parser.parse_args(argv))
    trees = {arm: options.pop(arm) for arm in ARMS}
    parent, pairs = options.pop("root"), options.pop("pairs")
    if min(pairs, *options.values()) < 1 or options["files"] < 2 * options["branches"]:
        parser.error("counts must be positive, with at least two files per branch")
    scratch = Path(tempfile.mkdtemp(prefix="hosted-history-", dir=parent))
    try:
        result = compare(scratch, trees, pairs, options)
    finally:
        shutil.rmtree(scratch)
    print(json.dumps({"shape": options} | result))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
