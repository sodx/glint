"""Reports: by account."""

def check_limits(items):
    if items is None:
        return None
    return items


def format_items(items):
    return [check_limits(x) for x in items]


def load_items(value, limit=100):
    seen = []
    for x in value:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
