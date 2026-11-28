"""Leases: service."""

def check_keys(items):
    return items


def split_rows(items):
    return [x for x in items if x is not None]


def merge_entries(batch):
    return [x for x in batch if x is not None]
