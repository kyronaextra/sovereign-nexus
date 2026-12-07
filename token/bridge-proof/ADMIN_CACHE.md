import os
import secrets
import requests
from fastapi import FastAPI, Header, HTTPException, Depends
from pydantic import BaseModel
from psycopg2 import connect, pool

# =============================================================================
# SOVEREIGN CONFIGURATION
# =============================================================================
S_OWNER_TOKEN = os.environ.get("S_OWNER_TOKEN", "Sovereign-Nexus-Master-Key")
GATEWAY_URL = os.environ.get("GATEWAY_URL", "http://jana-gateway:8080")
LEDGER_DB_URL = os.environ.get("LEDGER_DB_URL", "postgresql://user:pass@localhost/jana_ledger")

db_pool = pool.SimpleConnectionPool(1, 10, LEDGER_DB_URL)
app = FastAPI(title="Sovereign Nexus Admin Command Center")

class ResyncRequest(BaseModel):
    user_id: int
    reason: str = "Symmetry Reconciliation"
    force_correction: bool = False # If True, we don't just sync; we FIX the chain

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
# THE COMMAND CENTER LOGIC
# -----------------------------------------------------------------------------
@app.post("/Sovereign_Admin_Override")
async def sovereign_override(req: ResyncRequest, auth=Depends(verify_sovereign_auth)):
    """
    The Sovereign Override:
    1. Pulls truth from TON Blockchain via Gateway.
    2. Syncs local cache to match.
    3. IF force_correction is True: Triggers a mint for any missing tokens.
    """
    conn = db_pool.getconn()
    try:
        with conn.cursor() as cur:
            # 1. Resolve User Wallet
            cur.execute("SELECT ton_wallet, cached_token_balance FROM users WHERE user_id = %s", (req.user_id,))
            row = cur.fetchone()
            if not row: raise HTTPException(404, "User not found in Sovereign Ledger")
            
            wallet, cached_bal = row

            # 2. Get the FINALIZED balance from the chain (The Truth)
            res = requests.get(f"{GATEWAY_URL}/ton/balance/{wallet}")
            if res.status_code != 200:
                raise HTTPException(503, "Blockchain Truth unavailable")
            
            real_balance = res.json().get("balance") # Base units

            # 3. Handle "Force Correction" (The Money Maker part)
            # If the user is missing tokens they should have, we mint them NOW.
            if req.force_correction and real_balance < cached_bal:
                diff = cached_bal - real_balance
                print(f"🚨 Symmetry Gap Detected: User {req.user_id} missing {diff} units.")
                
                # Trigger the Gateway to mint the difference
                mint_res = requests.post(f"{GATEWAY_URL}/ton/mint", json={
                    "to": wallet,
                    "amount": diff,
                    "memo": f"Sovereign Correction: {req.reason}"
                })
                
                if mint_res.status_code == 200:
                    # Update the real_balance to reflect the new mint
                    real_balance += diff
                    print(f"✅ Symmetry Restored: {diff} units minted.")
                else:
                    raise HTTPException(500, "Sovereign Correction failed on-chain")

            # 4. Sync the Cache (Symmetry Reset)
            cur.execute(
                "UPDATE users SET cached_token_balance = %s WHERE user_id = %s",
                (real_balance, req.user_id)
            )
            
            # 5. Audit Trail
            cur.execute(
                "INSERT INTO jana_owner_cache_audit (scope, response, created_at) VALUES (%s, %s, NOW())",
                (f"Sovereign_Override: User {req.user_id}", f"Sync to {real_balance}. Correction: {req.force_correction}")
            )
            
            conn.commit()
            return {
                "status": "Symmetry Synchronized",
                "user_id": req.user_id,
                "final_balance": real_balance,
                "correction_applied": req.force_correction,
                "onchain_write": req.force_correction
            }

    except Exception as e:
        conn.rollback()
        raise HTTPException(500, f"Sovereign Override Failure: {str(e)}")
    finally:
        db_pool.putconn(conn)
