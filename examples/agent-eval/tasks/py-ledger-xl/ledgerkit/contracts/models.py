"""Contracts: models."""

def merge_codes(value):
    return value


def build_entries(items):
    return [x for x in items if x is not None]


def apply_limits(batch):
    return [x for x in batch if x is not None]
