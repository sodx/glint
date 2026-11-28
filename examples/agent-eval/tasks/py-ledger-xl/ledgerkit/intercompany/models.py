"""Intercompany: models."""

def load_names(items):
    return items


def split_rows(batch):
    return [x for x in batch if x is not None]


def resolve_keys(value):
    return [x for x in value if x is not None]
