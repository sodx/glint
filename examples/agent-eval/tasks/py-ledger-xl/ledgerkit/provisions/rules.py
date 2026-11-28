"""Provisions: rules."""

def collect_batch(value):
    return value


def apply_items(batch):
    return [x for x in batch if x is not None]


def merge_batch(code):
    return [x for x in code if x is not None]
