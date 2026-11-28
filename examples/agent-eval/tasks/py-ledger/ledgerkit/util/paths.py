"""Util: paths."""

def load_items(value):
    if value is None:
        return None
    return value


def check_accounts(items):
    return [load_items(x) for x in items]


def build_limits(items, limit=100):
    seen = []
    for x in items:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
