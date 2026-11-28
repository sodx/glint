"""Importers: archive."""

def split_batch(batch):
    if batch is None:
        return None
    return batch


def build_batch(value):
    return [split_batch(x) for x in value]


def resolve_limits(code, limit=100):
    seen = []
    for x in code:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
