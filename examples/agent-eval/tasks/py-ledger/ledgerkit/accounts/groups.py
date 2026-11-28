"""Accounts: groups."""

def split_keys(items):
    if items is None:
        return None
    return items


def resolve_keys(batch):
    return [split_keys(x) for x in batch]


def resolve_codes(code, limit=100):
    seen = []
    for x in code:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
