"""Integration tests for P5: custom rules, custom tracks & lap-sim preview, CAS GC, OIDC/GitHub SSO & security."""

from __future__ import annotations

import base64
import json
import time
from pathlib import Path
from typing import Any
from urllib.parse import parse_qs, urlparse

import httpx
import jwt
import yaml
from cryptography.hazmat.primitives.asymmetric import rsa
from fastapi.testclient import TestClient
from plugin_support import needs
from talos_ci.pipeline.runner import run_pipeline
from talos_ci.pipeline.schema import load_pipeline_config
from talos_ci.server.app import create_app
from talos_ci.server.settings import ServerSettings
from talos_ci.vcs import TalosRepository
from talos_ci.workers import WorkerContext

WRITE_HEADERS = {"X-Talos-Request": "1"}


def _create_standalone_app(tmp_path: Path):
    return create_app(ServerSettings(data_dir=tmp_path / "data", rate_limit_enabled=False))


def _init_project(client: TestClient, name: str, template: str = "fixture-panel") -> Path:
    r = client.post(
        "/api/projects",
        headers=WRITE_HEADERS,
        json={"name": name, "template": template},
    )
    assert r.status_code == 201, r.text
    assert client.app.state.projects.settings.data_dir is not None
    return Path(client.app.state.projects.settings.data_dir) / "repos" / name


@needs("aero", "lapsim")
def test_custom_regulation_rules_keepout_and_clearance(tmp_path: Path) -> None:
    with TestClient(_create_standalone_app(tmp_path)) as client:
        repo_dir = _init_project(client, "rules-car", "fsae-rear-wing")
        repo = TalosRepository.open(repo_dir)
        cfg = load_pipeline_config(repo_dir / "talos.yaml")
        res_ok = run_pipeline(repo, profile="fast", config=cfg, commit_message="Initial baseline")
        assert res_ok.passed

        raw_yaml = yaml.safe_load((repo_dir / "talos.yaml").read_text(encoding="utf-8"))
        raw_yaml["project"]["regulations"] = {
            "extends": "fsae-2026",
            "box_mm": {"x": [-150.0, 750.0], "y": [-700.0, 700.0], "z": [50.0, 1200.0]},
            "min_ground_clearance_mm": 900.0,
            "max_frontal_area_m2": 0.01,
            "keepout_boxes_mm": [
                {
                    "name": "driver_egress_zone",
                    "x": [-50.0, 500.0],
                    "y": [-200.0, 200.0],
                    "z": [600.0, 1100.0],
                }
            ],
        }
        (repo_dir / "talos.yaml").write_text(yaml.safe_dump(raw_yaml, sort_keys=False), encoding="utf-8")
        repo.add(["talos.yaml"])
        repo.commit("Add strict custom regulations + keepout zone")

        resp = client.get("/api/repos/rules-car/models/analysis", params={"rev": "HEAD", "path": "build/rear_wing.stl"})
        assert resp.status_code == 200, resp.text
        analysis = resp.json()
        legality = analysis["legality"]
        assert legality["compliant"] is False
        assert len(legality["keepout_boxes_mm"]) == 1
        assert legality["keepout_boxes_mm"][0]["name"] == "driver_egress_zone"
        joined = " | ".join(legality["violations"])
        assert "keep-out zone 'driver_egress_zone'" in joined
        assert "Ground clearance" in joined
        assert "Frontal area" in joined

        cfg_strict = load_pipeline_config(repo_dir / "talos.yaml")
        res_fail = run_pipeline(repo, profile="fast", config=cfg_strict, commit_message=None)
        assert res_fail.passed is False
        geom_gates = [g for g in res_fail.gates if g.stage == "geometry" and g.status == "fail"]
        assert geom_gates, f"Expected geometry gate failure, got {res_fail.gates}"


@needs("aero", "lapsim")
def test_custom_track_imports_lapsim_preview_and_worker(tmp_path: Path) -> None:
    from talos_ci.workers.lapsim import run_lapsim_worker

    with TestClient(_create_standalone_app(tmp_path)) as client:
        repo_dir = _init_project(client, "track-car", "fsae-rear-wing")
        main_tip = next(
            b["target"]
            for b in client.get("/api/repos/track-car/snapshots").json()["branches"]
            if b["name"] == "main"
        )
        xy_csv = "x_m,y_m\n0,0\n80,0\n105,30\n80,60\n0,60\n-25,30\n"
        r_xy = client.post(
            "/api/repos/track-car/tracks/import",
            headers=WRITE_HEADERS,
            json={
                "filename": "campus_lot.csv",
                "content": xy_csv,
                "name": "campus_lot",
                "closed_loop": True,
                "commit_branch": "main",
                "parent": main_tip,
            },
        )
        assert r_xy.status_code == 200, r_xy.text
        body_xy = r_xy.json()
        assert body_xy["committed"]["path"] == "tracks/campus_lot.json"
        assert body_xy["preview"]["track_length_m"] > 200.0
        assert body_xy["preview"]["baseline_lap_time_s"] > 5.0

        gps_csv = (
            "lat,lon\n"
            "12.8230,80.0440\n"
            "12.8230,80.0450\n"
            "12.8236,80.0454\n"
            "12.8240,80.0445\n"
            "12.8236,80.0437\n"
        )
        r_gps = client.post(
            "/api/repos/track-car/tracks/import",
            headers=WRITE_HEADERS,
            json={"filename": "gps_test.csv", "content": gps_csv, "name": "gps_lot"},
        )
        assert r_gps.status_code == 200, r_gps.text
        assert r_gps.json()["preview"]["track_length_m"] > 150.0

        curv_csv = (
            "distance_m,radius_m\n"
            "0,0\n"
            "50,0\n"
            "80,25\n"
            "130,0\n"
            "160,-30\n"
            "210,0\n"
        )
        r_curv = client.post(
            "/api/repos/track-car/tracks/import",
            headers=WRITE_HEADERS,
            json={"filename": "motec.csv", "content": curv_csv, "closed_loop": False},
        )
        assert r_curv.status_code == 200, r_curv.text
        assert r_curv.json()["preview"]["baseline_lap_time_s"] > 3.0

        gpx_xml = """<?xml version="1.0" encoding="UTF-8"?>
        <gpx version="1.1"><trk><trkseg>
          <trkpt lat="49.3270" lon="8.5650"/>
          <trkpt lat="49.3270" lon="8.5665"/>
          <trkpt lat="49.3278" lon="8.5670"/>
          <trkpt lat="49.3282" lon="8.5655"/>
          <trkpt lat="49.3276" lon="8.5646"/>
        </trkseg></trk></gpx>"""
        r_gpx = client.post(
            "/api/repos/track-car/tracks/import",
            headers=WRITE_HEADERS,
            json={"filename": "hockenheim_lot.gpx", "content": gpx_xml},
        )
        assert r_gpx.status_code == 200, r_gpx.text
        assert r_gpx.json()["preview"]["track_length_m"] > 200.0

        r_prev = client.post(
            "/api/repos/track-car/lapsim/preview",
            headers=WRITE_HEADERS,
            json={"rev": "main", "custom_track_path": "tracks/campus_lot.json"},
        )
        assert r_prev.status_code == 200, r_prev.text
        prev = r_prev.json()
        assert len(prev["results"]) == 1
        assert prev["results"][0]["circuit"] == "campus_lot"
        assert len(prev["results"][0]["points"]) >= 10

        repo = TalosRepository.open(repo_dir)
        (repo_dir / "tracks").mkdir(exist_ok=True)
        (repo_dir / "tracks" / "campus_lot.json").write_bytes(
            repo.read_snapshot_file("main", "tracks/campus_lot.json")
        )
        (repo_dir / "build").mkdir(exist_ok=True)
        (repo_dir / "build" / "aero_map.json").write_text(
            json.dumps({"reference_area_m2": 1.1, "cl": -2.5, "cd": 1.0, "front_balance_pct": 45.0}),
            encoding="utf-8",
        )
        ctx = WorkerContext(
            repo=repo,
            repo_root=repo_dir,
            stage_name="lapsim",
            profile="fast",
            regulation_profile="fsae-2026",
            inputs={
                "vehicle": repo_dir / "params" / "vehicle.yaml",
                "aero_map": repo_dir / "build" / "aero_map.json",
            },
            input_artifact_ids={},
            outputs={"summary": repo_dir / "results" / "lapsim_summary.json"},
            params={"circuits": ["fsae_skidpad", "tracks/campus_lot.json"]},
        )
        wres = run_lapsim_worker(ctx)
        assert wres.metrics["circuits_count"] == 2
        assert "campus_lot_lap_time_s" in wres.metrics
        assert "fsae_skidpad_lap_time_s" in wres.metrics


def test_project_mesh_settings_persist_and_inherit(fixture_plugin, tmp_path, monkeypatch):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "global"))
    with TestClient(_create_standalone_app(tmp_path)) as client:
        repo_dir = _init_project(client, "mesh-car")
        repo = TalosRepository.open(repo_dir)
        repo.config_set("compute.gpu", "true", global_=True)
        path = "/api/repos/mesh-car/settings/compute"
        assert client.get(path).json() == {
            "gpu": None, "machine_gpu": True, "backend": None, "machine_backend": "cuda",
            "ugrid": False, "polymesh_delta": False,
        }
        settings = {"gpu": False, "ugrid": True, "polymesh_delta": True, "backend": "vulkan"}
        saved = client.put(path, json=settings, headers=WRITE_HEADERS)
        assert saved.status_code == 200, saved.text
        assert saved.json() == {**settings, "machine_gpu": True, "machine_backend": "cuda"}
        assert TalosRepository.open(repo_dir).local_gpu_backend() == "vulkan"
        assert repo.config_get("compute.backend") == "vulkan"
        assert repo.config_get("compute.gpu") == "false"
        assert repo.config_get("codec.polymesh_delta") == "true"

        legacy = {"gpu": True, "ugrid": False, "polymesh_delta": False}
        saved = client.put(path, json=legacy, headers=WRITE_HEADERS)
        assert saved.status_code == 200, saved.text
        assert saved.json() == {
            **legacy, "backend": "vulkan", "machine_gpu": True, "machine_backend": "cuda",
        }
        repo.configure_mesh(gpu=False, ugrid=True, polymesh_delta=True)
        assert client.get(path).json() == {**settings, "machine_gpu": True, "machine_backend": "cuda"}

        invalid = settings | {"gpu": "some-library.so"}
        assert client.put(path, json=invalid, headers=WRITE_HEADERS).status_code == 422
        for backend in ("VULKAN", "auto", "some-library.so", False):
            invalid = legacy | {"backend": backend}
            assert client.put(path, json=invalid, headers=WRITE_HEADERS).status_code == 422
        assert client.get(path).json() == {**settings, "machine_gpu": True, "machine_backend": "cuda"}

        repo.config_set("compute.backend", "vulkan", global_=True)
        saved = client.put(path, json=settings | {"backend": "cuda"}, headers=WRITE_HEADERS)
        assert saved.status_code == 200, saved.text
        assert saved.json()["backend"] == "cuda"
        assert saved.json()["machine_backend"] == "vulkan"
        assert repo.config_get("compute.backend") == "cuda"
        inherited = settings | {"gpu": None, "backend": None}
        saved = client.put(path, json=inherited, headers=WRITE_HEADERS)
        assert saved.status_code == 200, saved.text
        assert saved.json() == {**inherited, "machine_gpu": True, "machine_backend": "vulkan"}
        assert repo.config_get("compute.backend") == "vulkan"
        assert repo.config_get("compute.gpu") == "true"
        reloaded = TalosRepository.open(repo_dir)
        assert reloaded.local_gpu_preference() is None
        assert reloaded.local_gpu_backend() is None


def test_storage_gc_protects_open_pr_snapshots_and_prunes_runs(
    fixture_plugin, tmp_path: Path
) -> None:
    with TestClient(_create_standalone_app(tmp_path)) as client:
        repo_dir = _init_project(client, "gc-car")
        policy = client.put("/api/repos/gc-car/settings/collab", headers=WRITE_HEADERS,
                            json={"auto_ci_on_pr": False, "auto_ci_on_push": False})
        assert policy.status_code == 200
        r_b1 = client.post(
            "/api/repos/gc-car/branches",
            headers=WRITE_HEADERS,
            json={"name": "pr-protected", "start": "main"},
        )
        assert r_b1.status_code in (200, 201), r_b1.text
        pr_parent = r_b1.json()["target"]
        pr_payload = "PR-PROTECTED-BLOB-" + ("X" * 16_000)
        r_f1 = client.post(
            "/api/repos/gc-car/commits",
            headers=WRITE_HEADERS,
            json={
                "branch": "pr-protected",
                "parent": pr_parent,
                "changes": [{"path": "notes/pr_data.txt", "text": pr_payload}],
                "message": "Commit protected PR data",
            },
        )
        assert r_f1.status_code in (200, 201), r_f1.text
        pr_snap = r_f1.json()["snapshot_id"]

        r_pr = client.post(
            "/api/repos/gc-car/pulls",
            headers=WRITE_HEADERS,
            json={
                "title": "Keep this snapshot alive",
                "source_branch": "pr-protected",
                "target_branch": "main",
            },
        )
        assert r_pr.status_code == 201, r_pr.text

        r_del1 = client.delete(
            "/api/repos/gc-car/branches",
            params={"name": "pr-protected", "force": True},
            headers=WRITE_HEADERS,
        )
        assert r_del1.status_code == 200, r_del1.text

        r_b2 = client.post(
            "/api/repos/gc-car/branches",
            headers=WRITE_HEADERS,
            json={"name": "orphan-branch", "start": "main"},
        )
        assert r_b2.status_code in (200, 201), r_b2.text
        orphan_parent = r_b2.json()["target"]
        orphan_payload = "ORPHAN-GARBAGE-BLOB-" + ("Y" * 32_000)
        r_f2 = client.post(
            "/api/repos/gc-car/commits",
            headers=WRITE_HEADERS,
            json={
                "branch": "orphan-branch",
                "parent": orphan_parent,
                "changes": [{"path": "notes/orphan.txt", "text": orphan_payload}],
                "message": "Commit orphan data",
            },
        )
        assert r_f2.status_code in (200, 201), r_f2.text
        r_del2 = client.delete(
            "/api/repos/gc-car/branches",
            params={"name": "orphan-branch", "force": True},
            headers=WRITE_HEADERS,
        )
        assert r_del2.status_code == 200, r_del2.text

        store = client.app.state.jobs.store(repo_dir)
        for idx in range(3):
            run = store.create_run(
                run_id=f"hist-run-{idx}",
                profile="fast",
                rev="main",
                actor="tester",
                actor_type="human",
                kind="pipeline",
                title=f"Historical run {idx}",
            )
            store.update_run(run["id"], state="succeeded", finished_at="2020-01-01T00:00:00Z")

        r_stat = client.get("/api/repos/gc-car/storage")
        assert r_stat.status_code == 200, r_stat.text
        stat = r_stat.json()
        assert stat["pinned_snapshot_count"] >= 1
        assert stat["gc_dry_run"]["snapshots_removed"] == 0

        r_gc = client.post(
            "/api/repos/gc-car/gc",
            headers=WRITE_HEADERS,
            json={
                "dry_run": False,
                "prune_now": True,
                "confirmed": True,
                "prune_runs": True,
                "keep_last_runs": 1,
                "max_run_age_days": 0,
            },
        )
        assert r_gc.status_code == 200, r_gc.text
        gc_body = r_gc.json()
        assert gc_body["gc"]["chunks_removed"] >= 1
        assert gc_body["gc"]["bytes_reclaimed"] > 0
        assert gc_body["pruned_runs"] == 2

        repo = TalosRepository.open(repo_dir)
        recovered = repo.read_snapshot_file(pr_snap, "notes/pr_data.txt").decode("utf-8")
        assert recovered == pr_payload


def _rsa_jwk_and_private_key() -> tuple[Any, dict[str, str]]:
    private_key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    pub_nums = private_key.public_key().public_numbers()

    def _b64u(val: int) -> str:
        length = (val.bit_length() + 7) // 8
        return base64.urlsafe_b64encode(val.to_bytes(length, "big")).rstrip(b"=").decode("ascii")

    jwk = {
        "kty": "RSA",
        "kid": "talos-test-rsa-1",
        "use": "sig",
        "alg": "RS256",
        "n": _b64u(pub_nums.n),
        "e": _b64u(pub_nums.e),
    }
    return private_key, jwk


def test_oidc_pkce_jwks_github_sso_and_security_headers(tmp_path: Path, monkeypatch) -> None:
    private_key, jwk = _rsa_jwk_and_private_key()
    issuer = "https://idp.example.edu"
    expected_nonce: dict[str, str] = {}
    next_email = {"value": "aero.lead@team.edu"}

    def mock_handler(request: httpx.Request) -> httpx.Response:
        url = str(request.url)
        if url == f"{issuer}/.well-known/openid-configuration":
            return httpx.Response(
                200,
                json={
                    "issuer": issuer,
                    "authorization_endpoint": f"{issuer}/authorize",
                    "token_endpoint": f"{issuer}/token",
                    "jwks_uri": f"{issuer}/jwks",
                },
            )
        if url == f"{issuer}/jwks":
            return httpx.Response(200, json={"keys": [jwk]})
        if url == f"{issuer}/token":
            now = int(time.time())
            id_token = jwt.encode(
                {
                    "iss": issuer,
                    "aud": "talos-client",
                    "sub": f"oidc-sub-{next_email['value']}",
                    "email": next_email["value"],
                    "name": "Aero Lead",
                    "preferred_username": next_email["value"].split("@")[0],
                    "nonce": expected_nonce["value"],
                    "iat": now,
                    "exp": now + 300,
                },
                private_key,
                algorithm="RS256",
                headers={"kid": jwk["kid"]},
            )
            return httpx.Response(200, json={"access_token": "tok", "id_token": id_token})
        if url == "https://github.com/login/oauth/access_token":
            return httpx.Response(200, json={"access_token": "gho_test_token"})
        if url == "https://api.github.com/user":
            return httpx.Response(
                200,
                json={"id": 4242, "login": "gh-racer", "name": "GitHub Racer", "email": "gh@team.edu"},
            )
        return httpx.Response(404, json={"error": f"Unhandled mock URL {url}"})

    transport = httpx.MockTransport(mock_handler)
    real_async_client = httpx.AsyncClient

    def patched_async_client(*args, **kwargs):
        kwargs["transport"] = transport
        return real_async_client(*args, **kwargs)

    monkeypatch.setattr("talos_ci.server.sso.httpx.AsyncClient", patched_async_client)

    settings = ServerSettings(
        data_dir=tmp_path / "srv",
        accounts_enabled=True,
        rate_limit_enabled=True,
        oidc_issuer=issuer,
        oidc_client_id="talos-client",
        oidc_client_secret="oidc-secret",
        oidc_display_name="University SSO",
        oidc_allowed_domains=("team.edu",),
        github_client_id="gh-client",
        github_client_secret="gh-secret",
    )
    app = create_app(settings)

    with TestClient(app) as client:
        r_prov = client.get("/api/auth/providers")
        assert r_prov.status_code == 200
        assert r_prov.headers["X-Content-Type-Options"] == "nosniff"
        assert r_prov.headers["X-Frame-Options"] == "DENY"
        assert r_prov.headers["Referrer-Policy"] == "same-origin"
        provs = {p["id"]: p for p in r_prov.json()["providers"]}
        assert "oidc" in provs and provs["oidc"]["name"] == "University SSO"
        assert "github" in provs

        r_login = client.get("/api/auth/oidc/login", follow_redirects=False)
        assert r_login.status_code == 302
        qs = parse_qs(urlparse(r_login.headers["location"]).query)
        assert qs["code_challenge_method"] == ["S256"]
        assert "code_challenge" in qs
        expected_nonce["value"] = qs["nonce"][0]

        r_cb = client.get(
            "/api/auth/oidc/callback",
            params={"code": "auth-code-1", "state": qs["state"][0]},
            follow_redirects=False,
        )
        assert r_cb.status_code == 302, r_cb.text
        assert r_cb.headers["location"] == "/"

        r_sess = client.get("/api/session")
        assert r_sess.status_code == 200
        user_info = r_sess.json()["user"]
        assert user_info["admin"] is True
        assert user_info["email"] == "aero.lead@team.edu"

        next_email["value"] = "outsider@evil.org"
        r_login2 = client.get("/api/auth/oidc/login", follow_redirects=False)
        qs2 = parse_qs(urlparse(r_login2.headers["location"]).query)
        expected_nonce["value"] = qs2["nonce"][0]
        r_cb2 = client.get(
            "/api/auth/oidc/callback",
            params={"code": "auth-code-2", "state": qs2["state"][0]},
            follow_redirects=False,
        )
        assert r_cb2.status_code == 403

        client.cookies.clear()
        r_gh = client.get("/api/auth/github/login", follow_redirects=False)
        assert r_gh.status_code == 302
        gh_state = parse_qs(urlparse(r_gh.headers["location"]).query)["state"][0]
        r_gh_cb = client.get(
            "/api/auth/github/callback",
            params={"code": "gh-code", "state": gh_state},
            follow_redirects=False,
        )
        assert r_gh_cb.status_code == 302, r_gh_cb.text
        r_gh_sess = client.get("/api/session")
        assert r_gh_sess.status_code == 200
        assert r_gh_sess.json()["user"]["username"] == "gh-racer"
        assert r_gh_sess.json()["user"]["admin"] is False

        statuses = []
        for _ in range(35):
            r = client.get("/api/auth/providers", headers={"X-Forwarded-For": "203.0.113.99"})
            statuses.append(r.status_code)
            if r.status_code == 429:
                assert int(r.headers["Retry-After"]) >= 1
                break
        assert 429 in statuses
