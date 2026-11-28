"""Subledger: store."""

def format_entries(rows):
    return rows


def apply_keys(rows):
    return [x for x in rows if x is not None]


def apply_items(value):
    return [x for x in value if x is not None]
