"""Owner-only finalized-balance cache reconciliation. No signing or settlement."""
from contextlib import closing
from dataclasses import dataclass
import json
import re
import secrets
import sqlite3
from uuid import UUID

from fastapi import FastAPI, Header, HTTPException
from pydantic import BaseModel, ConfigDict, Field

_ALLOWED_TEST_CHAINS = {"eip155:84532", "tvm:-3"}
_MAX_AMOUNT = 2**256 - 1
_UNIT = re.compile(r"[0-9a-f]{64}")


@dataclass(frozen=True)
class FinalizedBalance:
    chain: str
    asset: str
    wallet: str
    amount_units: int
    finalized_height: int
    block_id: str
    finalized: bool


class ResyncRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", str_strip_whitespace=True)
    request_id: UUID
    subject: str = Field(min_length=1, max_length=80, pattern=r"^[A-Za-z0-9_-]+$")
    reason: str = Field(min_length=3, max_length=160)


class Conflict(Exception):
    pass


class Cache:
    def __init__(self, path):
        self.path = path
        with closing(self.connect()) as conn, conn:
            conn.executescript("""
            CREATE TABLE IF NOT EXISTS jana_finalized_balance_cache (
              chain TEXT NOT NULL, asset TEXT NOT NULL, wallet TEXT NOT NULL,
              amount_units TEXT NOT NULL, finalized_height INTEGER NOT NULL, block_id TEXT NOT NULL,
              PRIMARY KEY (chain,asset,wallet)
            );
            CREATE TABLE IF NOT EXISTS jana_owner_cache_audit (
              request_id TEXT PRIMARY KEY, scope TEXT NOT NULL, response TEXT NOT NULL,
              created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            );
            """)

    def connect(self):
        return sqlite3.connect(self.path, timeout=3)

    @staticmethod
    def prior(conn, request_id, scope):
        prior = conn.execute("SELECT scope,response FROM jana_owner_cache_audit WHERE request_id=?",
                             (request_id,)).fetchone()
        if prior:
            if prior[0] != scope:
                raise Conflict("request_id already belongs to another resync")
            return {**json.loads(prior[1]), "replayed": True}
        return None

    def replay(self, request_id, scope):
        with closing(self.connect()) as conn:
            return self.prior(conn, request_id, scope)

    def apply(self, request_id, scope, snapshot):
        k = (snapshot.chain, snapshot.asset, snapshot.wallet)
        value = str(snapshot.amount_units)
        with closing(self.connect()) as conn, conn:
            conn.execute("BEGIN IMMEDIATE")
            prior = self.prior(conn, request_id, scope)
            if prior:
                return prior
            old = conn.execute(
                "SELECT amount_units,finalized_height,block_id FROM jana_finalized_balance_cache "
                "WHERE chain=? AND asset=? AND wallet=?", k).fetchone()
            if old and (snapshot.finalized_height < old[1] or
                        snapshot.finalized_height == old[1] and (value, snapshot.block_id) != (old[0], old[2])):
                raise Conflict("stale or conflicting finalized state; cache unchanged")
            if not old or snapshot.finalized_height > old[1]:
                conn.execute("""
                  INSERT INTO jana_finalized_balance_cache VALUES (?,?,?,?,?,?)
                  ON CONFLICT(chain,asset,wallet) DO UPDATE SET
                  amount_units=excluded.amount_units, finalized_height=excluded.finalized_height, block_id=excluded.block_id
                """, (*k, value, snapshot.finalized_height, snapshot.block_id))
            response = {"status": "cache_synced", "chain": snapshot.chain, "asset": snapshot.asset,
                        "wallet": snapshot.wallet, "old_units": old[0] if old else None,
                        "balance_units": value, "height": snapshot.finalized_height, "block_id": snapshot.block_id,
                        "onchain_write": False, "replayed": False}
            conn.execute("INSERT INTO jana_owner_cache_audit(request_id,scope,response) VALUES(?,?,?)",
                         (request_id, scope, json.dumps(response)))
            return response


def make_admin_app(*, db_path, owner_token, chain, asset, wallets, read_finalized):
    """Inject a trusted, read-only testnet adapter; the app has no public startup target."""
    if not isinstance(owner_token, str) or not re.fullmatch(r"[A-Za-z0-9._~-]{32,256}", owner_token):
        raise ValueError("owner authorization is not configured")
    if chain not in _ALLOWED_TEST_CHAINS or not asset or not wallets or not callable(read_finalized):
        raise ValueError("explicit testnet token, wallet bindings, and verified reader required")
    bound = dict(wallets)
    expected_auth = ("Bearer " + owner_token).encode()
    store = Cache(db_path)
    app = FastAPI(openapi_url=None, docs_url=None, redoc_url=None)

    @app.post("/Sovereign_Admin_Override")
    def synchronize(body: ResyncRequest, authorization: str | None = Header(default=None)):
        if not secrets.compare_digest(expected_auth, (authorization or "").encode()):
            raise HTTPException(401, "owner authorization required", headers={"WWW-Authenticate": "Bearer"})
        wallet = bound.get(body.subject)
        if wallet is None:
            raise HTTPException(404, "wallet is not linked")
        request_id = str(body.request_id)
        scope = json.dumps([chain, asset, wallet, body.subject, body.reason])
        try:
            replay = store.replay(request_id, scope)
            if replay:
                return replay
            try:
                observed = read_finalized(chain, asset, wallet)
            except Exception:
                raise HTTPException(503, "finalized balance unavailable; cache unchanged") from None
            if (not isinstance(observed, FinalizedBalance) or observed.finalized is not True or
                    (observed.chain, observed.asset, observed.wallet) != (chain, asset, wallet) or
                    type(observed.amount_units) is not int or not 0 <= observed.amount_units <= _MAX_AMOUNT or
                    type(observed.finalized_height) is not int or not 0 <= observed.finalized_height < 2**63 or
                    not isinstance(observed.block_id, str) or not _UNIT.fullmatch(observed.block_id)):
                raise HTTPException(503, "unverified balance; cache unchanged")
            return store.apply(request_id, scope, observed)
        except Conflict as exc:
            raise HTTPException(409, str(exc)) from None
        except sqlite3.Error:
            raise HTTPException(503, "cache storage unavailable") from None

    return app
