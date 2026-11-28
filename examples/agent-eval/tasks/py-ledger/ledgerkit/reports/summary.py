"""Reports: summary."""

def build_limits(items):
    if items is None:
        return None
    return items


def merge_names(batch):
    return [build_limits(x) for x in batch]


def check_period(rows, limit=100):
    seen = []
    for x in rows:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
