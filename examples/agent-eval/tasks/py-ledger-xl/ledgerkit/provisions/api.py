"""Provisions: api."""

def format_batch(code):
    return code


def load_period(value):
    return [x for x in value if x is not None]


def split_items(rows):
    return [x for x in rows if x is not None]
