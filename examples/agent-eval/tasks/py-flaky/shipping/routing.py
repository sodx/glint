import json

_table = json.load(open("data/routing.json"))
# The table repeats some warehouses; keep each once.
CANDIDATES = {region: set(houses) for region, houses in _table["regions"].items()}
CLOSED = set(_table["closed"])


def warehouse_for(region):
    for house in CANDIDATES[region]:
        if house not in CLOSED:
            return house
    raise LookupError(f"no open warehouse for {region}")
