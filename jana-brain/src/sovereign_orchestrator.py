"""Local proof: durable workflow and outbox, never a chain signer or verifier."""
from contextlib import closing
from dataclasses import dataclass
import hashlib
import re
import sqlite3

BASE = "eip155:84532"
HUB = "eip155:11155111"
TON = "tvm:-3"
ROUTES = {BASE: (BASE, HUB, TON), TON: (TON, HUB, BASE)}
KINDS = ("source_burn", "relay_delivery", "destination_mint")
PROBE_KINDS = ("source_message", "relay_message", "destination_message")
WORKFLOWS = {"token_fixture": KINDS, "message_only": PROBE_KINDS}
ID_RE = re.compile(r"[A-Za-z0-9:/.\-]{1,140}")
HASH_RE = re.compile(r"[0-9a-f]{64}")


@dataclass(frozen=True)
class FixtureReceipt:
    transfer: str
    step: int
    chain: str
    kind: str
    tx_hash: str
    event_index: int
    commitment: str
    finalized: bool
    success: bool
    mode: str = "local_simulation"


class SovereignOrchestrator:
    """Persist synthetic verified receipts and enqueue work transactionally.

    Production must replace fixture input with chain/provider-authenticated
    evidence. An outbox entry is not permission to mint, sign, or refund.
    """

    def __init__(self, database):
        self._db = sqlite3.connect(database, isolation_level=None)
        self._db.row_factory = sqlite3.Row
        self._db.execute("PRAGMA foreign_keys=ON")
        self._db.executescript("""
          CREATE TABLE IF NOT EXISTS transfers (
            id TEXT PRIMARY KEY, origin TEXT NOT NULL, commitment TEXT NOT NULL,
            step INTEGER NOT NULL DEFAULT 0 CHECK(step BETWEEN 0 AND 3));
          CREATE TABLE IF NOT EXISTS receipts (
            transfer TEXT NOT NULL REFERENCES transfers(id), step INTEGER NOT NULL,
            chain TEXT NOT NULL, tx_hash TEXT NOT NULL, event_index INTEGER NOT NULL,
            PRIMARY KEY(transfer,step), UNIQUE(chain,tx_hash,event_index));
          CREATE TABLE IF NOT EXISTS outbox (
            id TEXT PRIMARY KEY, transfer TEXT NOT NULL REFERENCES transfers(id),
            deliver_step INTEGER NOT NULL, target TEXT NOT NULL,
            done INTEGER NOT NULL DEFAULT 0, UNIQUE(transfer,deliver_step));
        """)

        columns = {row["name"] for row in self._db.execute("PRAGMA table_info(transfers)")}
        if "workflow" not in columns:
            self._db.execute("ALTER TABLE transfers ADD COLUMN workflow TEXT NOT NULL DEFAULT 'token_fixture'")

    def close(self):
        self._db.close()

    def start(self, transfer, origin, commitment, workflow="token_fixture"):
        if (not ID_RE.fullmatch(transfer) or origin not in ROUTES or not HASH_RE.fullmatch(commitment)
                or workflow not in WORKFLOWS):
            raise ValueError("invalid test transfer")
        self._db.execute("INSERT OR IGNORE INTO transfers(id,origin,commitment,workflow) VALUES(?,?,?,?)",
                         (transfer, origin, commitment, workflow))
        row = self._db.execute("SELECT * FROM transfers WHERE id=?", (transfer,)).fetchone()
        if (row["origin"], row["commitment"], row["workflow"]) != (origin, commitment, workflow):
            raise ValueError("transfer identity already bound")

    def record_fixture(self, r: FixtureReceipt):
        if (r.mode != "local_simulation" or r.finalized is not True or r.success is not True
                or type(r.step) is not int or not 0 <= r.step < len(KINDS)
                or not HASH_RE.fullmatch(r.tx_hash) or type(r.event_index) is not int
                or not 0 <= r.event_index < 2**31):
            raise ValueError("no verified finalized fixture receipt")
        self._db.execute("BEGIN IMMEDIATE")
        try:
            row = self._db.execute("SELECT * FROM transfers WHERE id=?", (r.transfer,)).fetchone()
            if not row:
                raise ValueError("unknown transfer")
            route = ROUTES[row["origin"]]
            if (r.chain, r.kind, r.commitment) != (route[r.step], WORKFLOWS[row["workflow"]][r.step], row["commitment"]):
                raise ValueError("receipt route or commitment mismatch")
            if r.step > row["step"]:
                raise ValueError("receipt arrived out of order")
            if r.step < row["step"]:
                prior = self._db.execute(
                    "SELECT chain,tx_hash,event_index FROM receipts WHERE transfer=? AND step=?",
                    (r.transfer, r.step)).fetchone()
                if prior is None or tuple(prior) != (r.chain, r.tx_hash, r.event_index):
                    raise ValueError("conflicting receipt")
                self._db.execute("COMMIT")
                return "already_recorded"
            self._db.execute("INSERT INTO receipts VALUES(?,?,?,?,?)",
                             (r.transfer, r.step, r.chain, r.tx_hash, r.event_index))
            self._db.execute("UPDATE transfers SET step=? WHERE id=?", (r.step + 1, r.transfer))
            self._db.execute("UPDATE outbox SET done=1 WHERE transfer=? AND deliver_step=?", (r.transfer, r.step))
            if r.step < 2:
                deliver_step = r.step + 1
                idem = hashlib.sha256(f"jana-bridge-fixture|{r.transfer}|{deliver_step}|{r.commitment}".encode()).hexdigest()
                self._db.execute("INSERT INTO outbox(id,transfer,deliver_step,target) VALUES(?,?,?,?)",
                                 (idem, r.transfer, deliver_step, route[deliver_step]))
            self._db.execute("COMMIT")
            if r.step != 2:
                return "queued_local"
            return "message_delivered_local" if row["workflow"] == "message_only" else "settled_local"
        except BaseException:
            self._db.execute("ROLLBACK")
            raise

    def queued(self):
        rows = self._db.execute(
            """SELECT o.id, o.transfer, o.deliver_step, o.target, r.tx_hash AS previous_tx
               FROM outbox o JOIN receipts r
               ON r.transfer=o.transfer AND r.step=o.deliver_step-1
               WHERE o.done=0 ORDER BY o.transfer,o.deliver_step""")
        return [dict(row) for row in rows]

    def audit(self, transfer):
        with closing(self._db.execute(
            "SELECT step,chain,tx_hash,event_index FROM receipts WHERE transfer=? ORDER BY step", (transfer,)
        )) as rows:
            return [dict(row) for row in rows]
