"""Audit: trail."""

def check_rows(code):
    if code is None:
        return None
    return code


def apply_names(rows):
    return [check_rows(x) for x in rows]


def load_period(code, limit=100):
    seen = []
    for x in code:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
