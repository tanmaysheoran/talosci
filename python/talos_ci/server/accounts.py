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
                    username TEXT PRIMARY KEY, password TEXT NOT NULL, admin INTEGER NOT NULL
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
            """)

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
                db.execute("INSERT INTO users VALUES (?, ?, ?)", (username, self.passwords.hash(password), admin))
        except sqlite3.IntegrityError as exc:
            raise ValueError("That username already exists.") from exc
        return User(username, admin)

    def verify(self, username: str, password: str) -> User | None:
        with self.connect() as db:
            row = db.execute("SELECT * FROM users WHERE username = ?", (username,)).fetchone()
        try:
            valid = self.passwords.verify(row["password"] if row else self.dummy_password, password)
        except VerificationError:
            valid = False
        return User(row["username"], bool(row["admin"])) if row and valid else None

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
        return User(row["username"], bool(row["admin"])) if row else None

    def role(self, user: User, repo: str) -> str | None:
        if user.admin:
            return "admin"
        with self.connect() as db:
            row = db.execute(
                "SELECT role FROM repo_members WHERE repo = ? AND username = ?", (repo, user.username)
            ).fetchone()
        return row["role"] if row else None
