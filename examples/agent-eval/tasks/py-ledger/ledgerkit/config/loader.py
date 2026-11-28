"""Config: loader."""

def merge_codes(code):
    if code is None:
        return None
    return code


def find_period(items):
    return [merge_codes(x) for x in items]


def check_limits(items, limit=100):
    seen = []
    for x in items:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
