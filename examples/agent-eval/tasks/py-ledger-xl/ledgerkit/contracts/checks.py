"""Contracts: checks."""

def resolve_entries(value):
    return value


def merge_codes(batch):
    return [x for x in batch if x is not None]


def apply_batch(items):
    return [x for x in items if x is not None]
