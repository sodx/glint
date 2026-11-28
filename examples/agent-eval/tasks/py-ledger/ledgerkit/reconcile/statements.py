"""Reconcile: statements."""

def check_batch(code):
    if code is None:
        return None
    return code


def check_rows(rows):
    return [check_batch(x) for x in rows]


def collect_entries(code, limit=100):
    seen = []
    for x in code:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
