"""Verify plugin routes, packaged assets and execution policy on the Workbench server."""

import pytest
from fastapi.testclient import TestClient
from plugin_support import SOURCES, missing_components
from talos_ci import TalosRepository, __version__, run_pipeline
from talos_ci.plugins import PLUGIN_GROUP, PluginError
from talos_ci.server import ServerSettings, create_app
from workbench_smoke import seed_plain

WRITE = {"X-Talos-Request": "1"}


def test_hosted_smoke_seed_runs_without_registered_workers(tmp_path):
    repo = TalosRepository.init(tmp_path)
    seed_plain(repo.root)
    report = run_pipeline(repo, actor_id="smoke")
    assert report.passed
    assert not report.stages


def _standalone(tmp_path, **options):
    app = create_app(ServerSettings(data_dir=tmp_path / "data", **options))
    return TestClient(app, base_url="https://talos.test")


def _run(client, project, **body):
    started = client.post(f"/api/repos/{project}/runs", json=body, headers=WRITE)
    if started.status_code != 202:
        return started, None
    run_id = started.json()["id"]
    with client.websocket_connect(f"/ws/repos/{project}/runs/{run_id}") as stream:
        while (event := stream.receive_json())["type"] not in {"done", "error"}:
            pass
    return started, event


def test_plugin_registry_publishes_only_packaged_assets(fixture_plugin, tmp_path):
    with _standalone(tmp_path) as client:
        assert client.app.version == __version__
        registry = client.get("/api/plugins").json()
        assert set(registry) == {"plugins", "templates"}
        assert "fixture-panel" in registry["templates"]
        assert {
            "id": "fixture",
            "js": "/api/plugins/fixture/index.js",
            "css": "/api/plugins/fixture/style.css",
        } in registry["plugins"]

        script = client.get("/api/plugins/fixture/index.js")
        assert script.content == (SOURCES / "talos_fixture" / "web" / "index.js").read_bytes()
        assert script.headers["content-type"].startswith("text/javascript")
        assert script.headers["cache-control"] == "no-cache"
        assert script.headers["x-content-type-options"] == "nosniff"
        style = client.get("/api/plugins/fixture/style.css")
        assert style.headers["content-type"].startswith("text/css")

        for path in (
            "fixture/private.txt",
            "fixture/__init__.py",
            "fixture/..%2F__init__.py",
            "fixture/%2Fetc%2Fpasswd",
            "absent/index.js",
        ):
            assert client.get(f"/api/plugins/{path}").status_code == 404, path

        project = client.post(
            "/api/projects", json={"name": "panel", "template": "fixture-panel"}, headers=WRITE
        )
        assert project.status_code == 201, project.text
        _, event = _run(client, "panel", rev="main", commit_message="outputs")
        assert event["type"] == "done", event
        diff = client.get("/api/repos/panel/diff", params={"base": "main", "head": "main"}).json()
        assert diff["panel_score"]["head"] == 0.6
        for template in ("absent", "../fixture-panel"):
            rejected = client.post(
                "/api/projects", json={"name": "other", "template": template}, headers=WRITE
            )
            assert rejected.status_code == 422


def test_hosted_plugin_routes_require_login_and_project_role(fixture_plugin, tmp_path):
    client = _standalone(tmp_path, accounts_enabled=True)
    client.app.state.accounts.add_user("owner", "a safe password", admin=True)
    client.app.state.accounts.add_user("reader", "another password")

    def login(user, password):
        client.cookies.clear()
        body = {"username": user, "password": password}
        assert client.post("/api/session", json=body, headers=WRITE).status_code == 200

    for path in ("plugins", "plugins/fixture/index.js", "repos/wing/fixture/ping"):
        assert client.get(f"/api/{path}").status_code == 401, path
    login("owner", "a safe password")
    for name in ("wing", "secret"):
        body = {"name": name}
        assert client.post("/api/projects", json=body, headers=WRITE).status_code == 201
    member = {"username": "reader", "role": "read"}
    path = "/api/admin/repos/wing/members"
    assert client.put(path, json=member, headers=WRITE).status_code == 200
    assert client.post("/api/repos/wing/fixture/write").status_code == 403
    write = client.post("/api/repos/wing/fixture/write", headers=WRITE)
    assert write.json() == {"role": "admin"}
    assert client.get("/api/repos/absent/fixture/ping").status_code == 404

    login("reader", "another password")
    assert client.get("/api/plugins/fixture/index.js").status_code == 200
    assert client.get("/api/repos/wing/fixture/ping").json() == {"repo": "wing"}
    assert client.get("/api/repos/secret/fixture/ping").status_code == 403
    assert client.post("/api/repos/wing/fixture/write", headers=WRITE).status_code == 403


def test_container_workers_from_plugins_keep_the_hosted_policy(fixture_plugin, tmp_path):
    with _standalone(tmp_path) as client:
        body = {"name": "panel", "template": "fixture-panel"}
        assert client.post("/api/projects", json=body, headers=WRITE).status_code == 201
        blocked, _ = _run(client, "panel", rev="main", profile="container")
        assert blocked.status_code == 403
        assert "fixture.container" in blocked.json()["detail"]
        _, event = _run(client, "panel", rev="main", profile="fast")
        assert event["type"] == "done", event


@pytest.mark.parametrize(
    ("source", "message"),
    [
        ("router = APIRouter()\n@router.get('/open')\ndef view(): ...", "must be an HTTP route"),
        (
            ("router = APIRouter(prefix='/api/repos/{repo}')\n"
            "@router.websocket('/stream')\nasync def view(websocket): ..."),
            "must be an HTTP route",
        ),
        (
            ("nested = APIRouter()\n@nested.get('/api/auth/open')\ndef view(): ...\n"
            "router = APIRouter()\nrouter.include_router(nested)"),
            "must be an HTTP route",
        ),
        (
            "router = APIRouter(prefix='/api/repos/{name}')\n@router.get('/diff')\ndef view(): ...",
            "must be an HTTP route",
        ),
        (
            "router = APIRouter(prefix='/api/repos/{repo}')\n@router.get('/diff')\ndef view(): ...",
            "redefines server routes",
        ),
        ("router = object()", "must declare 'router' as an APIRouter"),
    ],
)
def test_unsafe_plugin_routes_stop_the_server(source, message, distributions, tmp_path):
    distributions.install(
        "extra_dist",
        {PLUGIN_GROUP: {"extra": "extra_plugin:PLUGIN"}},
        {
            "extra_plugin": "PLUGIN = {'router': 'extra_routes:router'}",
            "extra_routes": f"from fastapi import APIRouter\n{source}\n",
        },
    )
    with pytest.raises(PluginError, match="extra") as error:
        _standalone(tmp_path)
    assert message in str(error.value)


def test_web_assets_cannot_leave_the_package(distributions, tmp_path):
    root = distributions.install(
        "extra_dist",
        {PLUGIN_GROUP: {"extra": "extra_plugin:PLUGIN"}},
        {
            "extra_plugin": "from pathlib import Path\n"
            "PLUGIN = {'web': Path(__file__).parent / 'web'}"
        },
    )
    with _standalone(tmp_path) as client:
        ids = [plugin["id"] for plugin in client.get("/api/plugins").json()["plugins"]]
        assert "extra" not in ids
    (tmp_path / "outside.js").write_text("secret")
    (root / "web").mkdir()
    (root / "web" / "index.js").symlink_to(tmp_path / "outside.js")
    with pytest.raises(PluginError, match="outside its package"):
        _standalone(tmp_path)


@pytest.mark.skipif(not missing_components("aero"), reason="The aero component is installed")
def test_server_without_motorsport_explains_missing_features(tmp_path):
    with _standalone(tmp_path) as client:
        assert client.post("/api/projects", json={"name": "wing"}, headers=WRITE).status_code == 201
        change = {"path": "notes.md", "text": "# Notes\n"}
        body = {"branch": "main", "parent": None, "message": "Start", "changes": [change]}
        first = client.post("/api/repos/wing/commits", json=body, headers=WRITE)
        assert first.status_code == 201, first.text
        refs = {"base": "main", "head": "main"}
        report = client.get("/api/repos/wing/report", params=refs)
        assert report.text.startswith("# TalosCI Engineering Review")
        missing = client.get("/api/repos/wing/report", params={**refs, "format": "fsae_design"})
        assert missing.status_code == 503
        assert "'aero' component" in missing.json()["detail"]
        seeded = client.post(
            "/api/projects", json={"name": "rear", "template": "fsae-rear-wing"}, headers=WRITE
        )
        assert seeded.status_code == 422
        assert "'motorsport' component" in seeded.json()["detail"]
