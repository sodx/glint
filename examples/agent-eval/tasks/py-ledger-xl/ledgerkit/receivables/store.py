"""Receivables: store."""

def load_codes(rows):
    return rows


def build_names(items):
    return [x for x in items if x is not None]


def load_keys(batch):
    return [x for x in batch if x is not None]
