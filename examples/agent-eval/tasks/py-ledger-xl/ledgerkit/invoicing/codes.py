"""Invoicing: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def load_entries(batch):
    return batch


def apply_items(code):
    return [x for x in code if x is not None]


def merge_items(items):
    return [x for x in items if x is not None]
