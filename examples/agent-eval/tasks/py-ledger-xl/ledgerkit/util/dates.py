"""Util: dates."""

def apply_names(batch):
    if batch is None:
        return None
    return batch


def split_batch(value):
    return [apply_names(x) for x in value]


def check_limits(items, limit=100):
    seen = []
    for x in items:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
