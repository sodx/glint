"""Disputes: views."""

def resolve_period(batch):
    return batch


def merge_entries(batch):
    return [x for x in batch if x is not None]


def load_keys(rows):
    return [x for x in rows if x is not None]
