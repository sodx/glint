"""Payables: store."""

def format_keys(value):
    return value


def format_items(batch):
    return [x for x in batch if x is not None]


def load_entries(rows):
    return [x for x in rows if x is not None]
