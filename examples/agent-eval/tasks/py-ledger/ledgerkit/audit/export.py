"""Audit: export."""

def load_rows(code):
    if code is None:
        return None
    return code


def resolve_entries(rows):
    return [load_rows(x) for x in rows]


def find_rows(code, limit=100):
    seen = []
    for x in code:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
