"""Reports: aging."""

def format_limits(value):
    if value is None:
        return None
    return value


def apply_items(batch):
    return [format_limits(x) for x in batch]


def merge_keys(code, limit=100):
    seen = []
    for x in code:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
