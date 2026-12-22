import os
import subprocess
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

import yaml


def workflow(name):
    source = Path(".github/workflows", f"{name}.yml")
    return yaml.load(source.read_text(), Loader=yaml.BaseLoader)


class PluginWorkflows(unittest.TestCase):
    def test_dispatch_reuses_the_uploaded_packages(self):
        config = workflow("plugins")
        inputs = config["on"]["workflow_dispatch"]["inputs"]
        steps = config["jobs"]["packages"]["steps"]
        upload = next(s for s in steps if "upload-artifact" in s.get("uses", ""))
        self.assertEqual(inputs["artifact_name"]["default"], upload["with"]["name"])

    def test_dispatch_checks_out_the_registered_repositories(self):
        config = workflow("plugins")["jobs"]["packages"]
        registry = yaml.safe_load(Path("docs/ARCHITECTURE.yaml").read_text())
        repos = registry["external_plugins"]["repositories"]
        self.assertIn("github.event_name == 'workflow_dispatch'", config["if"])
        checkouts = {
            Path(step["with"]["path"]).name: step["with"]["repository"]
            for step in config["steps"] if "repository" in step.get("with", {})
        }
        self.assertEqual(set(checkouts), set(repos))
        for name, repo in repos.items():
            remote = repo["registry"].removeprefix("https://github.com/").split("/blob/")[0]
            self.assertIn(f"'{remote}'", checkouts[name])

    def test_gate_installs_from_the_host_checkout(self):
        config = workflow("talos-pr-gate")
        steps = config["jobs"]["talos-gate"]["steps"]
        host = next(s for s in steps if "repository" in s.get("with", {}))
        packages = next(s for s in steps if "download-artifact" in s.get("uses", ""))
        install = next(s for s in steps if "uv sync" in s.get("run", ""))
        run = next(s for s in steps if s.get("id") == "talos_run")
        host_dir = host["with"]["path"]
        self.assertEqual(packages["with"]["path"], f"{host_dir}/wheels")
        self.assertEqual(install["working-directory"], host_dir)
        self.assertEqual(run["working-directory"], "project/${{ inputs.repo_dir }}")
        with TemporaryDirectory() as tmp:
            path_file = Path(tmp, "path")
            for components in ("ci", "ci openfoam"):
                result = subprocess.run(
                    ["bash", "-eu", "-c", 'uv() { printf "%s\\n" "$@"; }\n' + install["run"]],
                    cwd=tmp,
                    env={**os.environ, "GITHUB_PATH": str(path_file), "COMPONENTS": components},
                    check=True,
                    text=True,
                    capture_output=True,
                )
                args = result.stdout.splitlines()
                self.assertEqual(args[:2], ["sync", "--locked"])
                self.assertEqual(
                    [arg for arg in args if arg.startswith("--extra")],
                    [f"--extra={name}" for name in components.split()],
                )
                self.assertEqual(path_file.read_text().splitlines()[-1], f"{Path(tmp).resolve()}/.venv/bin")

    def test_builder_rejects_invalid_selections_before_building(self):
        builder = ["bash", "scripts/build-plugins.sh"]
        with TemporaryDirectory() as tmp:
            for args, message in (
                (["--unknown"], "Unknown option"),
                (["--only", "other"], "--only needs"),
                (["--only", "openfoam", tmp], "No talosci-openfoam checkout"),
            ):
                result = subprocess.run([*builder, *args], check=False, text=True, capture_output=True)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(message, result.stderr)

    def test_builder_recognizes_both_motorsport_checkout_names(self):
        for name in ("talosci-motorsports", "talosci-motorsport"):
            with self.subTest(name=name), TemporaryDirectory() as tmp:
                Path(tmp, name, ".git").mkdir(parents=True)
                result = subprocess.run(
                    ["bash", "scripts/build-plugins.sh", "--only", "motorsport", "--only", "lapsim", tmp],
                    check=False,
                    text=True,
                    capture_output=True,
                )
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("No talosci-lapsim checkout", result.stderr)
