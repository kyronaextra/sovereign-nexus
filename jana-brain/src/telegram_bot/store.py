"""Small SQLite state for the bot: x402 payment requests it issued, and sends it executed.

Not secret-bearing: addresses, amounts, tx hashes and glyph traces only. Lives in JANA_BOT_STATE_DIR
(never in git). Daily-cap accounting is here so it survives restarts.
"""
from __future__ import annotations

import sqlite3
import threading
import time
from pathlib import Path

SCHEMA = """
CREATE TABLE IF NOT EXISTS requests(
  id TEXT PRIMARY KEY, created_at INTEGER NOT NULL, created_block INTEGER NOT NULL,
  amount_units INTEGER NOT NULL, token TEXT NOT NULL, pay_to TEXT NOT NULL,
  commitment TEXT NOT NULL, payload BLOB NOT NULL,
  status TEXT NOT NULL DEFAULT 'pending', tx_hash TEXT, paid_block INTEGER, paid_units INTEGER);
CREATE TABLE IF NOT EXISTS sends(
  id TEXT PRIMARY KEY, ts INTEGER NOT NULL, to_addr TEXT NOT NULL, units INTEGER NOT NULL, token TEXT NOT NULL,
  status TEXT NOT NULL, tx_hash TEXT, glyph TEXT, reason TEXT, message TEXT, counted INTEGER NOT NULL DEFAULT 1);
"""


class CapExceeded(Exception):
    pass


class Store:
    def __init__(self, state_dir: str):
        if state_dir == ":memory:":
            path = ":memory:"
        else:
            Path(state_dir).mkdir(parents=True, exist_ok=True)
            path = str(Path(state_dir) / "jana-bot.sqlite")
        self._db = sqlite3.connect(path, check_same_thread=False)
        self._db.row_factory = sqlite3.Row
        self._lock = threading.RLock()
        with self._lock:
            self._db.executescript(SCHEMA)
            self._db.commit()

    # ---- payment requests (receive side) ----
    def add_request(self, rid, block, units, token, pay_to, commitment, payload: bytes, now=None):
        with self._lock:
            self._db.execute("INSERT INTO requests(id,created_at,created_block,amount_units,token,pay_to,commitment,payload) VALUES(?,?,?,?,?,?,?,?)",
                             (rid, int(now or time.time()), block, units, token, pay_to, commitment, payload))
            self._db.commit()

    def get_request(self, rid):
        with self._lock:
            r = self._db.execute("SELECT * FROM requests WHERE id=?", (rid,)).fetchone()
            return dict(r) if r else None

    def list_requests(self, limit=10, status=None):
        with self._lock:
            q, a = "SELECT * FROM requests", []
            if status:
                q += " WHERE status IN (%s)" % ",".join("?" * len(status))
                a += list(status)
            rows = self._db.execute(q + " ORDER BY created_at DESC, rowid DESC LIMIT ?", a + [limit]).fetchall()
            return [dict(r) for r in rows]

    def claimed_tx_hashes(self):
        with self._lock:
            return {r[0].lower() for r in self._db.execute("SELECT tx_hash FROM requests WHERE tx_hash IS NOT NULL")}

    def mark_request(self, rid, status, tx_hash=None, block=None, units=None):
        with self._lock:
            self._db.execute("UPDATE requests SET status=?, tx_hash=COALESCE(?,tx_hash), paid_block=COALESCE(?,paid_block), paid_units=COALESCE(?,paid_units) WHERE id=?",
                             (status, tx_hash, block, units, rid))
            self._db.commit()

    # ---- sends ----
    def daily_total(self, now=None) -> int:
        now = int(now or time.time())
        with self._lock:
            r = self._db.execute("SELECT COALESCE(SUM(units),0) FROM sends WHERE counted=1 AND ts>?", (now - 86400,)).fetchone()
            return int(r[0])

    def reserve_send(self, sid, to_addr, units, token, daily_cap_units, now=None):
        """Atomically check the rolling-24h cap and reserve the amount. Raises CapExceeded."""
        now = int(now or time.time())
        with self._lock:
            spent = self.daily_total(now)
            if spent + units > daily_cap_units:
                raise CapExceeded(spent)
            self._db.execute("INSERT INTO sends(id,ts,to_addr,units,token,status) VALUES(?,?,?,?,?,'executing')", (sid, now, to_addr, units, token))
            self._db.commit()

    def finish_send(self, sid, status, tx_hash, glyph, reason, message, counted):
        with self._lock:
            self._db.execute("UPDATE sends SET status=?,tx_hash=?,glyph=?,reason=?,message=?,counted=? WHERE id=?",
                             (status, tx_hash, glyph, reason, (message or "")[:300], 1 if counted else 0, sid))
            self._db.commit()

    def list_sends(self, limit=10):
        with self._lock:
            return [dict(r) for r in self._db.execute("SELECT * FROM sends ORDER BY ts DESC, rowid DESC LIMIT ?", (limit,))]
