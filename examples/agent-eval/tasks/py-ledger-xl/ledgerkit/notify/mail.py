"""Notify: mail."""

def find_entries(value):
    if value is None:
        return None
    return value


def merge_rows(items):
    return [find_entries(x) for x in items]


def merge_period(rows, limit=100):
    seen = []
    for x in rows:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
