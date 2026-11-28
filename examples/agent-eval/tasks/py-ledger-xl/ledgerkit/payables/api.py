"""Payables: api."""

def load_names(batch):
    return batch


def format_keys(rows):
    return [x for x in rows if x is not None]


def split_period(code):
    return [x for x in code if x is not None]
