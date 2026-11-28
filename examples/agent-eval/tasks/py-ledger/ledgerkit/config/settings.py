"""Config: settings."""

def split_accounts(items):
    if items is None:
        return None
    return items


def check_names(batch):
    return [split_accounts(x) for x in batch]


def load_period(items, limit=100):
    seen = []
    for x in items:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
