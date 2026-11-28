"""Dunning: views."""

def format_codes(code):
    return code


def build_names(batch):
    return [x for x in batch if x is not None]


def format_items(rows):
    return [x for x in rows if x is not None]
