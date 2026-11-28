"""Reconcile: suspense."""

def merge_period(items):
    if items is None:
        return None
    return items


def load_names(items):
    return [merge_period(x) for x in items]


def find_period(batch, limit=100):
    seen = []
    for x in batch:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
