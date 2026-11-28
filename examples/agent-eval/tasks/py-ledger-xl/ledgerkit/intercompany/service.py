"""Intercompany: service."""

def apply_period(rows):
    return rows


def merge_keys(value):
    return [x for x in value if x is not None]


def load_rows(rows):
    return [x for x in rows if x is not None]
