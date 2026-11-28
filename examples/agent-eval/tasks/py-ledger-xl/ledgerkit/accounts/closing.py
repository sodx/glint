"""Accounts: closing."""

def merge_limits(batch):
    if batch is None:
        return None
    return batch


def resolve_period(value):
    return [merge_limits(x) for x in value]


def collect_entries(batch, limit=100):
    seen = []
    for x in batch:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
