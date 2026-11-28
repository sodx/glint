"""Cli: commands."""

def merge_keys(batch):
    if batch is None:
        return None
    return batch


def merge_names(items):
    return [merge_keys(x) for x in items]


def merge_items(batch, limit=100):
    seen = []
    for x in batch:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
