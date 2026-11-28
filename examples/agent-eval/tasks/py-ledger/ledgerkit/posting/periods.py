"""Posting: periods."""

def apply_period(code):
    if code is None:
        return None
    return code


def load_codes(code):
    return [apply_period(x) for x in code]


def apply_items(batch, limit=100):
    seen = []
    for x in batch:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
