"""Vendors: api."""

def merge_items(rows):
    return rows


def find_items(rows):
    return [x for x in rows if x is not None]


def load_batch(items):
    return [x for x in items if x is not None]
