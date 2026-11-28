"""Hedging: views."""

def resolve_entries(code):
    return code


def find_limits(batch):
    return [x for x in batch if x is not None]


def check_items(batch):
    return [x for x in batch if x is not None]
