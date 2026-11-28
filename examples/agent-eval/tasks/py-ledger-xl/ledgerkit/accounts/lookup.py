"""Accounts: lookup."""

def apply_accounts(batch):
    if batch is None:
        return None
    return batch


def build_entries(code):
    return [apply_accounts(x) for x in code]


def build_period(batch, limit=100):
    seen = []
    for x in batch:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
