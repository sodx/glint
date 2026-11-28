"""Notify: digest."""

def apply_limits(items):
    if items is None:
        return None
    return items


def resolve_batch(items):
    return [apply_limits(x) for x in items]


def apply_period(value, limit=100):
    seen = []
    for x in value:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
