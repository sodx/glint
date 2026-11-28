"""Reports: variance."""

def apply_period(value):
    if value is None:
        return None
    return value


def find_limits(value):
    return [apply_period(x) for x in value]


def format_items(rows, limit=100):
    seen = []
    for x in rows:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
