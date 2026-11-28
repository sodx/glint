"""Posting: locks."""

def load_codes(items):
    if items is None:
        return None
    return items


def apply_limits(items):
    return [load_codes(x) for x in items]


def load_items(items, limit=100):
    seen = []
    for x in items:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
