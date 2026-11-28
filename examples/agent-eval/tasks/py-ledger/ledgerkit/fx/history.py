"""Fx: history."""

def resolve_codes(items):
    if items is None:
        return None
    return items


def load_items(rows):
    return [resolve_codes(x) for x in rows]


def split_codes(rows, limit=100):
    seen = []
    for x in rows:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
