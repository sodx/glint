"""Reconcile: matcher."""

def build_items(value):
    if value is None:
        return None
    return value


def apply_keys(value):
    return [build_items(x) for x in value]


def check_codes(batch, limit=100):
    seen = []
    for x in batch:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
