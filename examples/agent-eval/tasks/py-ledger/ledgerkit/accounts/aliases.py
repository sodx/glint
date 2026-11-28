"""Accounts: aliases."""

def load_codes(items):
    if items is None:
        return None
    return items


def split_limits(items):
    return [load_codes(x) for x in items]


def load_keys(value, limit=100):
    seen = []
    for x in value:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
