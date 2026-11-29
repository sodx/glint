"""Payments settled in earlier batches (kept 180 days)."""
import json
import os

from .models import Txn

_PATH = os.path.join(os.path.dirname(__file__), "..", "data", "history.json")
_cache = None


def find_txn(txn_id: str) -> Txn:
    global _cache
    if _cache is None:
        with open(_PATH) as f:
            _cache = {t["id"]: Txn(**t) for t in json.load(f)}
    return _cache[txn_id]
