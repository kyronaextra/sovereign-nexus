import os
import secrets
import requests
from fastapi import FastAPI, Header, HTTPException, Depends
from pydantic import BaseModel
from psycopg2 import connect, pool # Using Postgres for the Empire

# =============================================================================
# SOVEREIGN CONFIGURATION
# =============================================================================
S_OWNER_TOKEN = os.environ.get("S_OWNER_TOKEN", "Your-Super-Secret-Admin-Token")
GATEWAY_URL = os.environ.get("GATEWAY_URL", "http://jana-gateway:8080")
LEDGER_DB_URL = os.environ.get("LEDGER_DB_URL", "postgresql://user:pass@localhost/jana_ledger")

# DB Connection Pool for high-performance resyncs
db_pool = pool.SimpleConnectionPool(1, 10, LEDGER_DB_URL)

app = FastAPI(title="Sovereign Nexus Admin Panel")

class ResyncUser(BaseModel):
    user_id: int
    memo: str = "Sovereign Symmetry Reset"

# -----------------------------------------------------------------------------
# SECURITY: Timing-Attack Resistant Authorization
# -----------------------------------------------------------------------------
def verify_sovereign_auth(authorization: str = Header(default=None)):
    expected_auth = ("Bearer " + S_OWNER_TOKEN).encode()
    if not authorization or not secrets.compare_digest(expected_auth, authorization.encode()):
        raise HTTPException(
            status_code=401, 
            detail="Sovereign Authorization Required", 
            headers={"WWW-Authenticate": "Bearer"}
        )
    return True

# -----------------------------------------------------------------------------
# THE SYMMETRY ENGINE
# -----------------------------------------------------------------------------
@app.post("/admin/resync-balance")
async def resync_balance(req: ResyncUser, auth=Depends(verify_sovereign_auth)):
    """
    Sovereign Resync: 
    1. Pulls Truth from Blockchain via Go Gateway.
    2. Overwrites the local cache in PostgreSQL.
    3. Logs the action for the audit trail.
    """
    conn = db_pool.getconn()
    try:
        with conn.cursor() as cur:
            # 1. Fetch the user's wallet address from the ledger
            cur.execute("SELECT ton_wallet FROM users WHERE user_id = %s", (req.user_id,))
            row = cur.fetchone()
            if not row:
                raise HTTPException(status_code=404, detail="User not found in Sovereign Ledger")
            
            wallet = row[0]

            # 2. Call the Go Gateway to get the FINALIZED on-chain balance
            # This is the 'Truth' step.
            res = requests.get(f"{GATEWAY_URL}/ton/balance/{wallet}")
            if res.status_code != 200:
                raise HTTPException(status_code=503, detail="Blockchain Gateway unavailable")
            
            real_balance = res.json().get("balance") # Base units (int)

            # 3. Apply the truth to the cache
            cur.execute(
                "UPDATE users SET cached_token_balance = %s WHERE user_id = %s",
                (real_balance, req.user_id)
            )
            
            # 4. Log the resync to the audit table
            cur.execute(
                "INSERT INTO jana_owner_cache_audit (scope, response, created_at) VALUES (%s, %s, NOW())",
                (f"User {req.user_id} Resync", f"Synced to {real_balance}. Reason: {req.memo}")
            )
            
            conn.commit()
            return {
                "status": "Symmetry Restored",
                "user_id": req.user_id,
                "finalized_balance": real_balance,
                "action": "Cache Overwritten with Chain Truth"
            }

    except Exception as e:
        conn.rollback()
        raise HTTPException(status_code=500, detail=f"Symmetry Error: {str(e)}")
    finally:
        db_pool.putconn(conn)

# Start the app
if __name__ == "__main__":
    import uvicorn
    uvicorn.run(app, host="0.0.0.0", port=8000)