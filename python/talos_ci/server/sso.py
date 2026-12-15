"""OIDC (PKCE + JWKS RS256/ES256) and GitHub OAuth2 single sign-on routes."""

from __future__ import annotations

import base64
import hashlib
import hmac
import json
import secrets
import time
from typing import Any
from urllib.parse import urlencode

import httpx
from fastapi import APIRouter, HTTPException, Request
from fastapi.responses import RedirectResponse

from talos_ci.server.accounts import SESSION_SECONDS
from talos_ci.server.auth import COOKIE
from talos_ci.server.settings import ServerSettings

router = APIRouter(prefix="/api/auth", tags=["sso"])

SSO_STATE_COOKIE = "talos_sso_state"
SSO_STATE_TTL_S = 600


def _configured_providers(settings: ServerSettings) -> list[dict[str, Any]]:
    providers: list[dict[str, Any]] = []
    if settings.oidc_issuer and settings.oidc_client_id and settings.oidc_client_secret:
        providers.append(
            {
                "id": "oidc",
                "name": settings.oidc_display_name or "SSO",
                "login_url": "/api/auth/oidc/login",
            }
        )
    if settings.github_client_id and settings.github_client_secret:
        providers.append(
            {
                "id": "github",
                "name": "GitHub",
                "login_url": "/api/auth/github/login",
            }
        )
    return providers


def _state_secret(settings: ServerSettings) -> bytes:
    seed = (
        settings.oidc_client_secret
        or settings.github_client_secret
        or str(settings.data_dir or "talos-sso")
    )
    return hashlib.sha256(f"talos-sso-state:{seed}".encode()).digest()


def _sign_state_payload(payload: dict[str, Any], secret: bytes) -> str:
    raw = base64.urlsafe_b64encode(json.dumps(payload, separators=(",", ":")).encode("utf-8")).decode("ascii")
    sig = hmac.new(secret, raw.encode("ascii"), hashlib.sha256).hexdigest()
    return f"{raw}.{sig}"


def _verify_state_payload(token: str | None, secret: bytes) -> dict[str, Any]:
    if not token or "." not in token:
        raise HTTPException(400, "Missing or invalid SSO state cookie.")
    raw, sig = token.rsplit(".", 1)
    expected = hmac.new(secret, raw.encode("ascii"), hashlib.sha256).hexdigest()
    if not hmac.compare_digest(sig, expected):
        raise HTTPException(400, "SSO state signature mismatch.")
    try:
        data = json.loads(base64.urlsafe_b64decode(raw.encode("ascii")).decode("utf-8"))
    except (ValueError, UnicodeDecodeError) as exc:
        raise HTTPException(400, "Corrupt SSO state payload.") from exc
    if float(data.get("exp", 0)) < time.time():
        raise HTTPException(400, "SSO login session expired; please try again.")
    return data


def _pkce_challenge(verifier: str) -> str:
    digest = hashlib.sha256(verifier.encode("ascii")).digest()
    return base64.urlsafe_b64encode(digest).rstrip(b"=").decode("ascii")


def _callback_url(request: Request, provider: str) -> str:
    proto = request.headers.get("x-forwarded-proto") or request.url.scheme
    host = request.headers.get("x-forwarded-host") or request.headers.get("host") or request.url.netloc
    root_path = request.scope.get("root_path", "").rstrip("/")
    return f"{proto}://{host}{root_path}/api/auth/{provider}/callback"


async def _fetch_oidc_discovery(issuer: str, client: httpx.AsyncClient) -> dict[str, Any]:
    url = issuer.rstrip("/") + "/.well-known/openid-configuration"
    resp = await client.get(url)
    resp.raise_for_status()
    return resp.json()


async def _verify_id_token(
    id_token: str,
    *,
    jwks_uri: str,
    issuer: str,
    audience: str,
    nonce: str,
    client: httpx.AsyncClient,
) -> dict[str, Any]:
    try:
        import jwt
        from jwt import PyJWK
    except ImportError as exc:
        raise HTTPException(
            501,
            "OIDC verification requires PyJWT[crypto] (install with `pip install 'talosci[sso]'`).",
        ) from exc
    header = jwt.get_unverified_header(id_token)
    kid = header.get("kid")
    alg = header.get("alg") or "RS256"
    if alg not in {"RS256", "RS384", "RS512", "ES256", "ES384", "ES512"}:
        raise HTTPException(400, f"Unsupported OIDC signing algorithm: {alg}")

    jwks_resp = await client.get(jwks_uri)
    jwks_resp.raise_for_status()
    keys = jwks_resp.json().get("keys") or []
    jwk_dict = next((k for k in keys if not kid or k.get("kid") == kid), None)
    if jwk_dict is None:
        raise HTTPException(401, "Unable to find matching OIDC signing key in JWKS.")

    key_obj = PyJWK.from_dict(jwk_dict).key
    claims = jwt.decode(
        id_token,
        key_obj,
        algorithms=[alg],
        audience=audience,
        issuer=issuer,
    )
    if claims.get("nonce") != nonce:
        raise HTTPException(401, "OIDC nonce mismatch.")
    return claims


@router.get("/providers")
def list_auth_providers(request: Request) -> dict[str, Any]:
    settings: ServerSettings = request.app.state.projects.settings
    return {
        "mode": settings.mode,
        "password_enabled": settings.mode == "server",
        "providers": _configured_providers(settings) if settings.mode == "server" else [],
    }


@router.get("/{provider}/login")
async def sso_login(provider: str, request: Request) -> RedirectResponse:
    settings: ServerSettings = request.app.state.projects.settings
    if settings.mode != "server" or request.app.state.accounts is None:
        raise HTTPException(404, "SSO is only available when --accounts is enabled.")

    state = secrets.token_urlsafe(24)
    nonce = secrets.token_urlsafe(24)
    verifier = secrets.token_urlsafe(48)
    cb_url = _callback_url(request, provider)

    if provider == "oidc":
        if not (settings.oidc_issuer and settings.oidc_client_id and settings.oidc_client_secret):
            raise HTTPException(404, "OIDC SSO is not configured.")
        async with httpx.AsyncClient(timeout=10.0) as client:
            disc = await _fetch_oidc_discovery(settings.oidc_issuer, client)
        auth_ep = disc.get("authorization_endpoint")
        if not auth_ep:
            raise HTTPException(502, "OIDC discovery missing authorization_endpoint.")
        params = {
            "client_id": settings.oidc_client_id,
            "response_type": "code",
            "scope": "openid email profile",
            "redirect_uri": cb_url,
            "state": state,
            "nonce": nonce,
            "code_challenge": _pkce_challenge(verifier),
            "code_challenge_method": "S256",
        }
        target_url = f"{auth_ep}?{urlencode(params)}"
    elif provider == "github":
        if not (settings.github_client_id and settings.github_client_secret):
            raise HTTPException(404, "GitHub OAuth2 is not configured.")
        scope = "read:user user:email"
        if settings.github_allowed_orgs:
            scope += " read:org"
        params = {
            "client_id": settings.github_client_id,
            "redirect_uri": cb_url,
            "scope": scope,
            "state": state,
        }
        target_url = f"https://github.com/login/oauth/authorize?{urlencode(params)}"
    else:
        raise HTTPException(404, f"Unknown SSO provider: {provider}")

    cookie_val = _sign_state_payload(
        {
            "provider": provider,
            "state": state,
            "nonce": nonce,
            "verifier": verifier,
            "redirect_uri": cb_url,
            "exp": time.time() + SSO_STATE_TTL_S,
        },
        _state_secret(settings),
    )
    resp = RedirectResponse(url=target_url, status_code=302)
    secure_cookie = (request.headers.get("x-forwarded-proto") or request.url.scheme) == "https"
    resp.set_cookie(
        SSO_STATE_COOKIE,
        cookie_val,
        max_age=SSO_STATE_TTL_S,
        httponly=True,
        samesite="lax",
        secure=secure_cookie,
    )
    return resp


@router.get("/{provider}/callback")
async def sso_callback(
    provider: str,
    request: Request,
    code: str | None = None,
    state: str | None = None,
    error: str | None = None,
) -> RedirectResponse:
    if error:
        raise HTTPException(400, f"SSO provider returned error: {error}")
    if not code or not state:
        raise HTTPException(400, "Missing OAuth code or state parameter.")

    settings: ServerSettings = request.app.state.projects.settings
    accounts = request.app.state.accounts
    if settings.mode != "server" or accounts is None:
        raise HTTPException(404, "SSO is only available in server mode.")

    saved = _verify_state_payload(request.cookies.get(SSO_STATE_COOKIE), _state_secret(settings))
    if saved.get("provider") != provider or not hmac.compare_digest(str(saved.get("state")), state):
        raise HTTPException(400, "SSO state mismatch.")

    async with httpx.AsyncClient(timeout=15.0) as client:
        if provider == "oidc":
            assert settings.oidc_issuer and settings.oidc_client_id and settings.oidc_client_secret
            disc = await _fetch_oidc_discovery(settings.oidc_issuer, client)
            token_resp = await client.post(
                disc["token_endpoint"],
                data={
                    "grant_type": "authorization_code",
                    "code": code,
                    "redirect_uri": saved["redirect_uri"],
                    "client_id": settings.oidc_client_id,
                    "client_secret": settings.oidc_client_secret,
                    "code_verifier": saved["verifier"],
                },
                headers={"Accept": "application/json"},
            )
            token_resp.raise_for_status()
            tok_data = token_resp.json()
            id_token = tok_data.get("id_token")
            if not id_token:
                raise HTTPException(401, "OIDC provider did not return an id_token.")
            claims = await _verify_id_token(
                id_token,
                jwks_uri=disc["jwks_uri"],
                issuer=disc.get("issuer") or settings.oidc_issuer,
                audience=settings.oidc_client_id,
                nonce=str(saved["nonce"]),
                client=client,
            )
            subject = str(claims["sub"])
            email = claims.get("email")
            display_name = claims.get("name") or claims.get("preferred_username")
            preferred = str(claims.get("preferred_username") or (email.split("@")[0] if email else subject))
            if settings.oidc_allowed_domains:
                domain = email.rsplit("@", 1)[-1].lower() if isinstance(email, str) and "@" in email else ""
                allowed = {d.lower().lstrip("@") for d in settings.oidc_allowed_domains}
                if domain not in allowed:
                    raise HTTPException(403, f"Email domain '{domain or 'unknown'}' is not permitted on this server.")
        elif provider == "github":
            assert settings.github_client_id and settings.github_client_secret
            token_resp = await client.post(
                "https://github.com/login/oauth/access_token",
                data={
                    "client_id": settings.github_client_id,
                    "client_secret": settings.github_client_secret,
                    "code": code,
                    "redirect_uri": saved["redirect_uri"],
                },
                headers={"Accept": "application/json"},
            )
            token_resp.raise_for_status()
            access_token = token_resp.json().get("access_token")
            if not access_token:
                raise HTTPException(401, "GitHub did not return an access_token.")
            gh_headers = {"Authorization": f"Bearer {access_token}", "Accept": "application/vnd.github+json"}
            u_resp = await client.get("https://api.github.com/user", headers=gh_headers)
            u_resp.raise_for_status()
            gh_user = u_resp.json()
            subject = str(gh_user["id"])
            preferred = str(gh_user.get("login") or f"gh-{subject}")
            display_name = gh_user.get("name") or preferred
            email = gh_user.get("email")
            if not email:
                em_resp = await client.get("https://api.github.com/user/emails", headers=gh_headers)
                if em_resp.is_success:
                    primary = next((e for e in em_resp.json() if e.get("primary") and e.get("verified")), None)
                    if primary:
                        email = primary.get("email")
            if settings.github_allowed_orgs:
                orgs_resp = await client.get("https://api.github.com/user/orgs", headers=gh_headers)
                user_orgs = {o["login"].lower() for o in orgs_resp.json()} if orgs_resp.is_success else set()
                allowed_orgs = {o.lower() for o in settings.github_allowed_orgs}
                if not (user_orgs & allowed_orgs):
                    raise HTTPException(403, "Your GitHub account is not a member of an allowed organization.")
        else:
            raise HTTPException(404, f"Unknown SSO provider: {provider}")

    user = accounts.find_or_provision_sso_user(
        provider=provider,
        subject=subject,
        preferred_username=preferred,
        email=email,
        display_name=display_name,
    )
    secret_session = accounts.session(user)
    root_path = request.scope.get("root_path", "").rstrip("/")
    resp = RedirectResponse(url=f"{root_path}/", status_code=302)
    resp.delete_cookie(SSO_STATE_COOKIE)
    secure_cookie = (request.headers.get("x-forwarded-proto") or request.url.scheme) == "https"
    resp.set_cookie(
        COOKIE,
        secret_session,
        max_age=SESSION_SECONDS,
        httponly=True,
        samesite="lax",
        secure=secure_cookie,
    )
    return resp
