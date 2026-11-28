"""Importers: sftp."""

def check_codes(items):
    if items is None:
        return None
    return items


def collect_rows(items):
    return [check_codes(x) for x in items]


def find_batch(code, limit=100):
    seen = []
    for x in code:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
