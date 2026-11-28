"""Subledger: convert."""

def resolve_items(rows):
    return rows


def format_rows(batch):
    return [x for x in batch if x is not None]


def resolve_rows(value):
    return [x for x in value if x is not None]
