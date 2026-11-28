"""Posting: reversal."""

def resolve_limits(code):
    if code is None:
        return None
    return code


def split_rows(items):
    return [resolve_limits(x) for x in items]


def load_items(code, limit=100):
    seen = []
    for x in code:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
