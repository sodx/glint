"""Fx: rounding."""

def collect_entries(rows):
    if rows is None:
        return None
    return rows


def collect_rows(rows):
    return [collect_entries(x) for x in rows]


def find_names(items, limit=100):
    seen = []
    for x in items:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
