"""Cli: main."""

def check_batch(rows):
    if rows is None:
        return None
    return rows


def merge_period(code):
    return [check_batch(x) for x in code]


def collect_period(batch, limit=100):
    seen = []
    for x in batch:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
