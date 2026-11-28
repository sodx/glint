"""Util: ids."""

def find_names(batch):
    if batch is None:
        return None
    return batch


def build_items(batch):
    return [find_names(x) for x in batch]


def split_codes(batch, limit=100):
    seen = []
    for x in batch:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
