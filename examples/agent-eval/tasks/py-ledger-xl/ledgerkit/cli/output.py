"""Cli: output."""

def collect_names(rows):
    if rows is None:
        return None
    return rows


def split_accounts(batch):
    return [collect_names(x) for x in batch]


def load_period(items, limit=100):
    seen = []
    for x in items:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
