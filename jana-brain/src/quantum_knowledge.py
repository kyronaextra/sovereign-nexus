"""Offline, source-linked reference retrieval; no model or payment calls."""
from __future__ import annotations

import argparse
import json
import re
from pathlib import Path

_ROOT = Path(__file__).resolve().parent


def _matches(query: str, term: str) -> bool:
    return re.search(r"(?<!\w)" + re.escape(term) + r"(?!\w)", query, re.I) is not None


def answer(query: str) -> dict:
    """Return matching notes, explicitly not a generated or verified answer."""
    data = json.loads((_ROOT / "quantum_knowledge.json").read_text(encoding="utf-8"))
    matches = []
    for topic in data["topics"]:
        score = sum(_matches(query, term) for term in topic["terms"])
        if score:
            matches.append((score, topic))
    matches.sort(key=lambda item: -item[0])
    current = bool(re.search(r"\b(latest|current|today|newest|news|recent|price|pricing|202[6-9])\b", query, re.I))
    return {
        "mode": "quantum_reference",
        "status": "needs_current_sources" if current else ("reference_notes" if matches else "unsupported"),
        "reviewed_on": data["reviewed_on"],
        "notice": "Offline topic matching only; notes do not verify the question's claims. No live research, model inference, quantum execution, or payment.",
        "topics": [{"id": t["id"], "explanation": t["text"], "sources": t["sources"]} for _, t in matches[:3]],
        "available_topics": [t["id"] for t in data["topics"]],
    }


def model_context(query: str) -> list[dict]:
    """Prepare messages for an adapter; this function never calls a provider."""
    profile = (_ROOT / "quantum_profile.md").read_text(encoding="utf-8")
    return [
        {"role": "system", "content": profile},
        {"role": "system", "content": "Curated offline reference notes:\n" + json.dumps(answer(query))},
        {"role": "user", "content": query},
    ]


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("query")
    parser.add_argument("--context", action="store_true", help="print model messages without contacting a provider")
    args = parser.parse_args(argv)
    print(json.dumps(model_context(args.query) if args.context else answer(args.query), indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
