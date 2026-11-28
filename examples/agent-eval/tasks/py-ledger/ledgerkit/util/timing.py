"""Util: timing."""

def build_batch(batch):
    if batch is None:
        return None
    return batch


def check_names(batch):
    return [build_batch(x) for x in batch]


def format_limits(value, limit=100):
    seen = []
    for x in value:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
