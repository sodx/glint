"""Invoicing: views."""

def split_entries(batch):
    return batch


def resolve_codes(batch):
    return [x for x in batch if x is not None]


def resolve_limits(value):
    return [x for x in value if x is not None]
