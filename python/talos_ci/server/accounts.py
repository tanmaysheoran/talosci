"""SQLite-backed users, sessions, personal tokens, and repo membership."""

import hashlib
import re
import secrets
import sqlite3
import time
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path

from argon2 import PasswordHasher
from argon2.exceptions import VerificationError

SESSION_SECONDS = 14 * 24 * 60 * 60
ROLE_LEVELS = {"read": 1, "write": 2, "admin": 3}
NAME = re.compile(r"[a-zA-Z0-9][a-zA-Z0-9_.-]{0,63}\Z")


@dataclass(frozen=True)
class User:
    username: str
    admin: bool = False
    display_name: str | None = None
    email: str | None = None

    @property
    def commit_author(self) -> str:
        name = (self.display_name or "").strip()
        email = (self.email or "").strip()
        if name and email:
            return f"{name} <{email}>"
        if name:
            return name
        if email:
            return email
        return self.username


def _user_from_row(row: sqlite3.Row) -> User:
    keys = row.keys()
    return User(
        username=row["username"],
        admin=bool(row["admin"]),
        display_name=row["display_name"] if "display_name" in keys else None,
        email=row["email"] if "email" in keys else None,
    )


def _validate_profile(display_name: str | None, email: str | None) -> tuple[str | None, str | None]:
    clean_name = display_name.strip() if display_name is not None else None
    if clean_name == "":
        clean_name = None
    if clean_name is not None and any(ch in clean_name for ch in ("<", ">", "\n", "\r")):
        raise ValueError("Display name cannot contain '<', '>', or newlines.")

    clean_email = email.strip() if email is not None else None
    if clean_email == "":
        clean_email = None
    if clean_email is not None:
        if any(ch.isspace() for ch in clean_email) or any(ch in clean_email for ch in ("<", ">", "\n", "\r")):
            raise ValueError("Email must not contain spaces, '<', '>', or newlines.")
        local, sep, domain = clean_email.partition("@")
        if not sep or not local or not domain or "@" in domain:
            raise ValueError("Enter a valid email address.")
    return clean_name, clean_email


def token_hash(value: str) -> str:
    return hashlib.sha256(value.encode()).hexdigest()


class Accounts:
    def __init__(self, data_dir: Path) -> None:
        data_dir.mkdir(parents=True, exist_ok=True)
        self.path = data_dir / "server.sqlite"
        self.passwords = PasswordHasher()
        self.dummy_password = self.passwords.hash(secrets.token_hex(16))
        with self.connect() as db:
            db.executescript("""
                CREATE TABLE IF NOT EXISTS users (
                    username TEXT PRIMARY KEY,
                    password TEXT NOT NULL,
                    admin INTEGER NOT NULL,
                    display_name TEXT,
                    email TEXT
                );
                CREATE TABLE IF NOT EXISTS sessions (
                    hash TEXT PRIMARY KEY, username TEXT NOT NULL REFERENCES users, expires INTEGER NOT NULL
                );
                CREATE TABLE IF NOT EXISTS tokens (
                    id TEXT PRIMARY KEY, hash TEXT UNIQUE NOT NULL,
                    username TEXT NOT NULL REFERENCES users, label TEXT NOT NULL, created INTEGER NOT NULL
                );
                CREATE TABLE IF NOT EXISTS repo_members (
                    repo TEXT NOT NULL, username TEXT NOT NULL REFERENCES users,
                    role TEXT NOT NULL CHECK(role IN ('read', 'write', 'admin')),
                    PRIMARY KEY(repo, username)
                );
                CREATE TABLE IF NOT EXISTS quotas (
                    scope TEXT NOT NULL CHECK(scope IN ('user', 'repo')),
                    name TEXT NOT NULL, atr_units REAL NOT NULL CHECK(atr_units >= 0),
                    PRIMARY KEY(scope, name)
                );
                CREATE TABLE IF NOT EXISTS oidc_identities (
                    provider TEXT NOT NULL,
                    subject TEXT NOT NULL,
                    username TEXT NOT NULL REFERENCES users ON DELETE CASCADE,
                    email TEXT,
                    created INTEGER NOT NULL,
                    PRIMARY KEY(provider, subject)
                );
            """)
            cols = {row["name"] for row in db.execute("PRAGMA table_info(users)")}
            if "display_name" not in cols:
                db.execute("ALTER TABLE users ADD COLUMN display_name TEXT")
            if "email" not in cols:
                db.execute("ALTER TABLE users ADD COLUMN email TEXT")

    @contextmanager
    def connect(self):
        db = sqlite3.connect(self.path)
        db.row_factory = sqlite3.Row
        db.execute("PRAGMA foreign_keys = ON")
        try:
            with db:
                yield db
        finally:
            db.close()

    def add_user(self, username: str, password: str, *, admin: bool = False) -> User:
        if NAME.fullmatch(username) is None:
            raise ValueError("Use 1–64 letters, digits, dots, underscores, or hyphens for a username.")
        if not 8 <= len(password) <= 1024:
            raise ValueError("Password must be 8–1024 characters.")
        try:
            with self.connect() as db:
                db.execute(
                    "INSERT INTO users (username, password, admin) VALUES (?, ?, ?)",
                    (username, self.passwords.hash(password), admin),
                )
        except sqlite3.IntegrityError as exc:
            raise ValueError("That username already exists.") from exc
        return User(username, admin)

    def update_profile(
        self,
        username: str,
        display_name: str | None = None,
        email: str | None = None,
    ) -> User:
        clean_name, clean_email = _validate_profile(display_name, email)
        with self.connect() as db:
            db.execute(
                "UPDATE users SET display_name = ?, email = ? WHERE username = ?",
                (clean_name, clean_email, username),
            )
            row = db.execute("SELECT * FROM users WHERE username = ?", (username,)).fetchone()
        if row is None:
            raise ValueError("User not found.")
        return _user_from_row(row)

    def verify(self, username: str, password: str) -> User | None:
        with self.connect() as db:
            row = db.execute("SELECT * FROM users WHERE username = ?", (username,)).fetchone()
        try:
            valid = self.passwords.verify(row["password"] if row else self.dummy_password, password)
        except VerificationError:
            valid = False
        return _user_from_row(row) if row and valid else None

    def session(self, user: User) -> str:
        secret = secrets.token_urlsafe(32)
        now = int(time.time())
        with self.connect() as db:
            db.execute("DELETE FROM sessions WHERE expires <= ?", (now,))
            db.execute("INSERT INTO sessions VALUES (?, ?, ?)", (
                token_hash(secret), user.username, now + SESSION_SECONDS,
            ))
        return secret

    def delete_session(self, secret: str) -> None:
        with self.connect() as db:
            db.execute("DELETE FROM sessions WHERE hash = ?", (token_hash(secret),))

    def issue_token(self, username: str, label: str) -> dict:
        secret = "talos_" + secrets.token_urlsafe(32)
        token_id = secrets.token_hex(12)
        with self.connect() as db:
            db.execute("INSERT INTO tokens VALUES (?, ?, ?, ?, ?)", (
                token_id, token_hash(secret), username, label, int(time.time()),
            ))
        return {"id": token_id, "token": secret}

    def identify(self, cookie: str | None, token: str | None) -> User | None:
        with self.connect() as db:
            if token:
                row = db.execute(
                    "SELECT users.* FROM users JOIN tokens USING(username) WHERE hash = ?",
                    (token_hash(token),),
                ).fetchone()
            elif cookie:
                row = db.execute(
                    "SELECT users.* FROM users JOIN sessions USING(username) WHERE hash = ? AND expires > ?",
                    (token_hash(cookie), int(time.time())),
                ).fetchone()
            else:
                row = None
        return _user_from_row(row) if row else None

    def role(self, user: User, repo: str) -> str | None:
        if user.admin:
            return "admin"
        with self.connect() as db:
            row = db.execute(
                "SELECT role FROM repo_members WHERE repo = ? AND username = ?", (repo, user.username)
            ).fetchone()
        return row["role"] if row else None

    def roles_for_user(self, user: User) -> dict[str, str]:
        with self.connect() as db:
            rows = db.execute(
                "SELECT repo, role FROM repo_members WHERE username = ?", (user.username,)
            ).fetchall()
        return {row["repo"]: row["role"] for row in rows}

    def find_or_provision_sso_user(
        self,
        *,
        provider: str,
        subject: str,
        preferred_username: str,
        email: str | None = None,
        display_name: str | None = None,
    ) -> User:
        """Look up an existing SSO identity or safely provision a new local user linked to `(provider, subject)`."""
        clean_name, clean_email = _validate_profile(display_name, email)
        with self.connect() as db:
            existing = db.execute(
                "SELECT users.* FROM users JOIN oidc_identities USING(username) WHERE provider = ? AND subject = ?",
                (provider, subject),
            ).fetchone()
            if existing is not None:
                if (clean_name and not existing["display_name"]) or (clean_email and not existing["email"]):
                    db.execute(
                        "UPDATE users SET display_name = COALESCE(display_name, ?), email = COALESCE(email, ?) WHERE username = ?",
                        (clean_name, clean_email, existing["username"]),
                    )
                    existing = db.execute("SELECT * FROM users WHERE username = ?", (existing["username"],)).fetchone()
                return _user_from_row(existing)  # type: ignore[arg-type]

            # Generate a valid, collision-free username
            base = re.sub(r"[^a-zA-Z0-9_.-]+", "-", preferred_username.strip()).strip(".-_")[:48]
            if not base or not base[0].isalnum():
                base = f"user-{secrets.token_hex(4)}"
            candidate = base
            suffix = 1
            while db.execute("SELECT 1 FROM users WHERE username = ?", (candidate,)).fetchone() is not None:
                suffix += 1
                candidate = f"{base[:54]}-{suffix}"

            # First provisioned user on a brand-new server becomes admin; subsequent users are standard members
            user_count = int(db.execute("SELECT COUNT(*) AS c FROM users").fetchone()["c"])
            is_admin = 1 if user_count == 0 else 0
            # Unusable random password for SSO-only accounts
            pw_hash = self.passwords.hash(secrets.token_urlsafe(48))
            db.execute(
                "INSERT INTO users(username, password, admin, display_name, email) VALUES (?, ?, ?, ?, ?)",
                (candidate, pw_hash, is_admin, clean_name, clean_email),
            )
            db.execute(
                "INSERT INTO oidc_identities(provider, subject, username, email, created) VALUES (?, ?, ?, ?, ?)",
                (provider, subject, candidate, clean_email, int(time.time())),
            )
            row = db.execute("SELECT * FROM users WHERE username = ?", (candidate,)).fetchone()
        return _user_from_row(row)  # type: ignore[arg-type]
