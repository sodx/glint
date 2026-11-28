"""Importers: legacy csv."""

def resolve_rows(rows):
    if rows is None:
        return None
    return rows


def build_accounts(rows):
    return [resolve_rows(x) for x in rows]


def collect_items(items, limit=100):
    seen = []
    for x in items:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
