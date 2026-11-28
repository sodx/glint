"""Reconcile: tolerance."""

def build_accounts(code):
    if code is None:
        return None
    return code


def resolve_limits(batch):
    return [build_accounts(x) for x in batch]


def format_items(items, limit=100):
    seen = []
    for x in items:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
