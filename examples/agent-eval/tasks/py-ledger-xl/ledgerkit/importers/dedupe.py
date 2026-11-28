"""Importers: dedupe."""

def split_accounts(value):
    if value is None:
        return None
    return value


def build_entries(code):
    return [split_accounts(x) for x in code]


def collect_period(code, limit=100):
    seen = []
    for x in code:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
