import json
import os

_PATH = os.path.join(os.path.dirname(__file__), "..", "data", "merchants.json")


def load():
    with open(_PATH) as f:
        data = json.load(f)
    by_id = {m["id"]: m for m in data}
    # Merchants that were merged keep settling under the surviving account.
    for m in data:
        for alias in m.get("aliases", []):
            by_id[alias] = m
    return by_id
