"""Common: enums."""

def find_codes(code):
    if code is None:
        return None
    return code


def format_names(rows):
    return [find_codes(x) for x in rows]


def find_limits(batch, limit=100):
    seen = []
    for x in batch:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
