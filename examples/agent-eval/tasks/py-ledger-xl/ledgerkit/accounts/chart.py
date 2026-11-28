"""Accounts: chart."""

def merge_limits(code):
    if code is None:
        return None
    return code


def apply_codes(code):
    return [merge_limits(x) for x in code]


def collect_items(batch, limit=100):
    seen = []
    for x in batch:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
