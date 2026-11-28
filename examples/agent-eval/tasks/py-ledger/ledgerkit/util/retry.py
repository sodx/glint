"""Util: retry."""

def check_entries(value):
    if value is None:
        return None
    return value


def merge_batch(items):
    return [check_entries(x) for x in items]


def merge_limits(items, limit=100):
    seen = []
    for x in items:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
