"""Small SQLite state for the bot: requests, sends, authorized sellers, and /start contacts.

Lives in JANA_BOT_STATE_DIR (telegram-data/, never in git). Not secret-bearing: public addresses,
amounts, tx hashes, Telegram user ids and usernames only. Daily-cap accounting survives restarts.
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
CREATE TABLE IF NOT EXISTS sellers(
  user_id INTEGER PRIMARY KEY, added_at INTEGER NOT NULL, added_by INTEGER,
  wallet TEXT, wallet_set_at INTEGER);
CREATE TABLE IF NOT EXISTS contacts(
  user_id INTEGER PRIMARY KEY, username TEXT, first_seen INTEGER NOT NULL, last_seen INTEGER NOT NULL);
"""
# Columns added after the first deploy (existing telegram-data/ DBs). Each is IF-missing.
NEW_REQUEST_COLS = (
    ("created_by", "INTEGER"),
    ("seller_units", "INTEGER"),
    ("fee_units", "INTEGER NOT NULL DEFAULT 0"),
    ("fee_to", "TEXT"),
    ("seller_tx", "TEXT"),
    ("fee_tx", "TEXT"),
    ("seller_block", "INTEGER"),
    ("fee_block", "INTEGER"),
    ("glyph", "TEXT"),
)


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
            have = {r[1] for r in self._db.execute("PRAGMA table_info(requests)")}
            for name, decl in NEW_REQUEST_COLS:
                if name not in have:
                    self._db.execute(f"ALTER TABLE requests ADD COLUMN {name} {decl}")
            self._db.commit()

    # ---- contacts (so the owner can /addseller @username of someone who has /start-ed) ----
    def touch_contact(self, user_id: int, username: str | None = None, now=None):
        now = int(now or time.time())
        uname = (username or "").lstrip("@").strip() or None
        with self._lock:
            row = self._db.execute("SELECT user_id FROM contacts WHERE user_id=?", (user_id,)).fetchone()
            if row:
                if uname:
                    self._db.execute("UPDATE contacts SET username=?, last_seen=? WHERE user_id=?", (uname, now, user_id))
                else:
                    self._db.execute("UPDATE contacts SET last_seen=? WHERE user_id=?", (now, user_id))
            else:
                self._db.execute("INSERT INTO contacts(user_id,username,first_seen,last_seen) VALUES(?,?,?,?)",
                                 (user_id, uname, now, now))
            self._db.commit()

    def contact_by_id(self, user_id: int):
        with self._lock:
            r = self._db.execute("SELECT * FROM contacts WHERE user_id=?", (user_id,)).fetchone()
            return dict(r) if r else None

    def contact_by_username(self, username: str):
        uname = (username or "").lstrip("@").strip()
        if not uname:
            return None
        with self._lock:
            r = self._db.execute("SELECT * FROM contacts WHERE username=? COLLATE NOCASE", (uname,)).fetchone()
            return dict(r) if r else None

    # ---- sellers (allowlist; not in git) ----
    def add_seller(self, user_id: int, added_by: int | None, now=None) -> bool:
        """True if newly added, False if already a seller."""
        now = int(now or time.time())
        with self._lock:
            try:
                self._db.execute("INSERT INTO sellers(user_id,added_at,added_by) VALUES(?,?,?)", (user_id, now, added_by))
                self._db.commit()
                return True
            except sqlite3.IntegrityError:
                return False

    def remove_seller(self, user_id: int) -> bool:
        with self._lock:
            n = self._db.execute("DELETE FROM sellers WHERE user_id=?", (user_id,)).rowcount
            self._db.commit()
            return n > 0

    def is_seller(self, user_id: int | None) -> bool:
        if user_id is None:
            return False
        with self._lock:
            return self._db.execute("SELECT 1 FROM sellers WHERE user_id=?", (user_id,)).fetchone() is not None

    def get_seller(self, user_id: int):
        with self._lock:
            r = self._db.execute("SELECT * FROM sellers WHERE user_id=?", (user_id,)).fetchone()
            return dict(r) if r else None

    def list_sellers(self):
        with self._lock:
            rows = self._db.execute(
                "SELECT s.*, c.username FROM sellers s LEFT JOIN contacts c ON c.user_id=s.user_id ORDER BY s.added_at"
            ).fetchall()
            return [dict(r) for r in rows]

    def set_seller_wallet(self, user_id: int, wallet: str, now=None) -> None:
        now = int(now or time.time())
        with self._lock:
            n = self._db.execute("UPDATE sellers SET wallet=?, wallet_set_at=? WHERE user_id=?", (wallet, now, user_id)).rowcount
            self._db.commit()
            if n != 1:
                raise KeyError("not a seller")

    # ---- payment requests ----
    def add_request(self, rid, block, units, token, pay_to, commitment, payload: bytes, now=None,
                    created_by=None, seller_units=None, fee_units=0, fee_to=None):
        with self._lock:
            self._db.execute(
                "INSERT INTO requests(id,created_at,created_block,amount_units,token,pay_to,commitment,payload,"
                "created_by,seller_units,fee_units,fee_to) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
                (rid, int(now or time.time()), block, units, token, pay_to, commitment, payload,
                 created_by, seller_units if seller_units is not None else units, fee_units or 0, fee_to),
            )
            self._db.commit()

    def get_request(self, rid):
        with self._lock:
            r = self._db.execute("SELECT * FROM requests WHERE id=?", (rid,)).fetchone()
            return dict(r) if r else None

    def list_requests(self, limit=10, status=None, created_by=None):
        with self._lock:
            q, a = "SELECT * FROM requests WHERE 1=1", []
            if status:
                q += " AND status IN (%s)" % ",".join("?" * len(status))
                a += list(status)
            if created_by is not None:
                q += " AND created_by=?"
                a.append(created_by)
            rows = self._db.execute(q + " ORDER BY created_at DESC, rowid DESC LIMIT ?", a + [limit]).fetchall()
            return [dict(r) for r in rows]

    def claimed_tx_hashes(self):
        with self._lock:
            out = set()
            for r in self._db.execute("SELECT tx_hash, seller_tx, fee_tx FROM requests"):
                for h in r:
                    if h:
                        out.add(h.lower())
            return out

    def mark_request(self, rid, status, tx_hash=None, block=None, units=None, seller_tx=None, fee_tx=None,
                     seller_block=None, fee_block=None, glyph=None):
        with self._lock:
            self._db.execute(
                "UPDATE requests SET status=?, tx_hash=COALESCE(?,tx_hash), paid_block=COALESCE(?,paid_block), "
                "paid_units=COALESCE(?,paid_units), seller_tx=COALESCE(?,seller_tx), fee_tx=COALESCE(?,fee_tx), "
                "seller_block=COALESCE(?,seller_block), fee_block=COALESCE(?,fee_block), glyph=COALESCE(?,glyph) WHERE id=?",
                (status, tx_hash, block, units, seller_tx, fee_tx, seller_block, fee_block, glyph, rid),
            )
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
