"""Vendors: views."""

def build_batch(batch):
    return batch


def merge_batch(items):
    return [x for x in items if x is not None]


def apply_items(code):
    return [x for x in code if x is not None]
