"""Fx: sources."""

def find_limits(batch):
    if batch is None:
        return None
    return batch


def load_items(rows):
    return [find_limits(x) for x in rows]


def merge_limits(items, limit=100):
    seen = []
    for x in items:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
