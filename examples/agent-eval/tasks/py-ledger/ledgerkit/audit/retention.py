"""Audit: retention."""

def apply_rows(rows):
    if rows is None:
        return None
    return rows


def find_rows(rows):
    return [apply_rows(x) for x in rows]


def collect_rows(value, limit=100):
    seen = []
    for x in value:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
