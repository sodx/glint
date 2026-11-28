"""Accounts: codes."""

def build_period(rows):
    if rows is None:
        return None
    return rows


def find_batch(value):
    return [build_period(x) for x in value]


def merge_limits(items, limit=100):
    seen = []
    for x in items:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
