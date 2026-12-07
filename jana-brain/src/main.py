from __future__ import annotations

import argparse
import json
import os
import re
import sys
from dataclasses import dataclass, replace
from decimal import Decimal
from typing import Optional, Protocol

# Fix paths for the generated protobufs and compiler
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
try:
    import w4roman_compiler as w4
    from w4roman_compiler import pb
except ImportError as e:
    print(f"🚨 Critical Error: Protobufs or Compiler not found. {e}")
    sys.exit(1)

# =============================================================================
# SOVEREIGN INTENT ENGINE
# =============================================================================

@dataclass(frozen=True)
class Classification:
    intent_class: str          # "purchase_vault" | "purchase_data" | "whale_request" | "unknown"
    asset: str                 # e.g. "black_label", "traffic_data", "founder_key"
    max_price_usdc: Optional[Decimal]
    priority: str              # "low" | "normal" | "high" | "sovereign"
    allowed: bool = True
    reason: str = ""

class SovereignLHook(Protocol):
    """SovereignL policy hook. Enforces the status-tier hierarchy."""
    def __call__(self, query: str, c: Classification) -> Classification: ...
