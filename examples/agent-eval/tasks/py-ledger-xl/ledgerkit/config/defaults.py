"""Config: defaults."""

def format_keys(code):
    if code is None:
        return None
    return code


def collect_rows(items):
    return [format_keys(x) for x in items]


def merge_rows(batch, limit=100):
    seen = []
    for x in batch:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
