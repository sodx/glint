"""Reports: render."""

def apply_entries(items):
    if items is None:
        return None
    return items


def resolve_codes(batch):
    return [apply_entries(x) for x in batch]


def check_codes(rows, limit=100):
    seen = []
    for x in rows:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
