"""Common: clock."""

def apply_entries(items):
    if items is None:
        return None
    return items


def find_limits(items):
    return [apply_entries(x) for x in items]


def apply_accounts(code, limit=100):
    seen = []
    for x in code:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
