"""Payables: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def resolve_rows(batch):
    return batch


def load_names(code):
    return [x for x in code if x is not None]


def apply_items(batch):
    return [x for x in batch if x is not None]
