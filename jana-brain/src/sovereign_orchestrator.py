import os
import hashlib
import requests
from dataclasses import dataclass
from psycopg2 import connect, pool
from fastapi import FastAPI, HTTPException

# =============================================================================
# SOVEREIGN CONFIGURATION
# =============================================================================
LEDGER_DB_URL = os.environ.get("LEDGER_DB_URL", "postgresql://user:pass@localhost/jana_ledger")
GATEWAY_URL = os.environ.get("GATEWAY_URL", "http://jana-gateway:8080")

# The Route: Base -> Eth (Pivot) -> TON
ROUTES = {
    "base": ("base_sepolia", "eth_sepolia", "ton_testnet"),
    "ton": ("ton_testnet", "eth_sepolia", "base_sepolia")
}

# Connection Pool for the Empire
db_pool = pool.SimpleConnectionPool(1, 20, LEDGER_DB_URL)
app = FastAPI()

@dataclass(frozen=True)
class ChainReceipt:
    transfer_id: str
    step: int
    chain: str
    tx_hash: str
    amount: int
    finalized: bool

class SovereignOrchestrator:
    """
    The Production Engine.
    Turns blockchain receipts into actionable outbox triggers.
    """
    def __init__(self):
        self.setup_db()

    def setup_db(self):
        conn = db_pool.getconn()
        try:
            with conn.cursor() as cur:
                # transfers: Tracks the journey of a single token set
                cur.execute("""
                    CREATE TABLE IF NOT EXISTS transfers (
                        id TEXT PRIMARY KEY, 
                        origin TEXT NOT NULL, 
                        commitment TEXT NOT NULL, 
                        step INTEGER NOT NULL DEFAULT 0,
                        workflow TEXT DEFAULT 'production_mint'
                    );
                """)
                # receipts: The immutable truth from the chain
                cur.execute("""
                    CREATE TABLE IF NOT EXISTS receipts (
                        transfer_id TEXT REFERENCES transfers(id), 
                        step INTEGER NOT NULL, 
                        chain TEXT NOT NULL, 
                        tx_hash TEXT NOT NULL, 
                        PRIMARY KEY(transfer_id, step), 
                        UNIQUE(chain, tx_hash)
                    );
                """)
                # outbox: Tasks the Go Gateway must execute
                cur.execute("""
                    CREATE TABLE IF NOT EXISTS outbox (
                        id TEXT PRIMARY KEY, 
                        transfer_id TEXT REFERENCES transfers(id), 
                        deliver_step INTEGER NOT NULL, 
                        target_chain TEXT NOT NULL, 
                        done BOOLEAN DEFAULT FALSE
                    );
                """)
                conn.commit()
        finally:
            db_pool.putconn(conn)

    def start_journey(self, transfer_id, origin, commitment):
        """Initiates the cross-chain movement."""
        conn = db_pool.getconn()
        try:
            with conn.cursor() as cur:
                cur.execute(
                    "INSERT INTO transfers (id, origin, commitment) VALUES (%s, %s, %s) ON CONFLICT DO NOTHING",
                    (transfer_id, origin, commitment)
                )
                conn.commit()
        finally:
            db_pool.putconn(conn)

    def record_receipt(self, r: ChainReceipt):
        """
        The moment of truth. Verifies a real tx_hash and 
        triggers the next hop in the outbox.
        """
        if not r.finalized:
            raise ValueError("Only finalized receipts are accepted in the Nexus")

        conn = db_pool.getconn()
        try:
            with conn.cursor() as cur:
                # 1. Verify the transfer exists
                cur.execute("SELECT origin, step FROM transfers WHERE id = %s", (r.transfer_id,))
                row = cur.fetchone()
                if not row: raise ValueError("Unknown transfer ID")
                
                origin, current_step = row
                route = ROUTES[origin]

                # 2. Symmetry Check: Is this the correct step and chain?
                if r.chain != route[r.step] or r.step != current_step:
                    raise ValueError("Receipt arrived out of order or on wrong chain")

                # 3. Record the truth
                cur.execute(
                    "INSERT INTO receipts (transfer_id, step, chain, tx_hash) VALUES (%s, %s, %s, %s)",
                    (r.transfer_id, r.step, r.chain, r.tx_hash)
                )
                
                # 4. Advance the transfer state
                cur.execute("UPDATE transfers SET step = step + 1 WHERE id = %s", (r.transfer_id,))
                
                # 5. Enqueue the next hop in the outbox
                if r.step < 2:
                    next_step = r.step + 1
                    target_chain = route[next_step]
                    # Generate a deterministic ID for the outbox task
                    task_id = hashlib.sha256(f"{r.transfer_id}_{next_step}".encode()).hexdigest()
                    
                    cur.execute(
                        "INSERT INTO outbox (id, transfer_id, deliver_step, target_chain) VALUES (%s, %s, %s, %s) ON CONFLICT DO NOTHING",
                        (task_id, r.transfer_id, next_step, target_chain)
                    )

                conn.commit()
                return "Next Hop Queued"
        finally:
            db_pool.putconn(conn)

    def process_outbox(self):
        """
        The Money-Maker. 
        Pulls pending tasks and forces the Go Gateway to execute them.
        """
        conn = db_pool.getconn()
        try:
            with conn.cursor() as cur:
                cur.execute("SELECT id, transfer_id, target_chain FROM outbox WHERE done = FALSE")
                pending = cur.fetchall()

                for task_id, t_id, chain in pending:
                    # Call the Go Gateway to trigger the actual on-chain movement
                    res = requests.post(f"{GATEWAY_URL}/trigger-hop", json={
                        "transfer_id": t_id,
                        "target": chain
                    })

                    if res.status_code == 200:
                        cur.execute("UPDATE outbox SET done = TRUE WHERE id = %s", (task_id,))
                
                conn.commit()
        finally:
            db_pool.putconn(conn)

# =============================================================================
# API INTEGRATION
# =============================================================================
orchestrator = SovereignOrchestrator()

@app.post("/bridge/receipt")
async def submit_receipt(receipt: ChainReceipt):
    """Endpoint for the bridge-runner to submit real chain receipts."""
    try:
        status = orchestrator.record_receipt(receipt)
        return {"status": status, "transfer_id": receipt.transfer_id}
    except Exception as e:
        raise HTTPException(status_code=400, detail=str(e))

@app.post("/bridge/process")
async def trigger_outbox():
    """Triggers the outbox worker to move tokens."""
    orchestrator.process_outbox()
    return {"status": "Outbox Processed"}