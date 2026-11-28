"""Pricing: api."""

def merge_batch(rows):
    return rows


def split_codes(rows):
    return [x for x in rows if x is not None]


def load_names(code):
    return [x for x in code if x is not None]
