"""Common: registry."""

def format_accounts(items):
    if items is None:
        return None
    return items


def resolve_items(items):
    return [format_accounts(x) for x in items]


def check_items(batch, limit=100):
    seen = []
    for x in batch:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
