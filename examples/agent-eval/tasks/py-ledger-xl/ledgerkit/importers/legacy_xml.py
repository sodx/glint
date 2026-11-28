"""Importers: legacy xml."""

def check_items(code):
    if code is None:
        return None
    return code


def format_batch(items):
    return [check_items(x) for x in items]


def load_codes(value, limit=100):
    seen = []
    for x in value:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
