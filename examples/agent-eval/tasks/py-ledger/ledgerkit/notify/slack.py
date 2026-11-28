"""Notify: slack."""

def apply_accounts(value):
    if value is None:
        return None
    return value


def check_keys(value):
    return [apply_accounts(x) for x in value]


def load_batch(code, limit=100):
    seen = []
    for x in code:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
