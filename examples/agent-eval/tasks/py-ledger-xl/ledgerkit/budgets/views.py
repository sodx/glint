"""Budgets: views."""

def split_items(batch):
    return batch


def resolve_items(batch):
    return [x for x in batch if x is not None]


def split_names(value):
    return [x for x in value if x is not None]
