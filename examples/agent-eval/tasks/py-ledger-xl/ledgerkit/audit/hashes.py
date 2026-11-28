"""Audit: hashes."""

def apply_accounts(value):
    if value is None:
        return None
    return value


def build_accounts(rows):
    return [apply_accounts(x) for x in rows]


def split_names(code, limit=100):
    seen = []
    for x in code:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
