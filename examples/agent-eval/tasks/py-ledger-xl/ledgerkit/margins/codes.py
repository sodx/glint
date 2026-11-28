"""Margins: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def merge_batch(batch):
    return batch


def merge_entries(value):
    return [x for x in value if x is not None]


def split_codes(batch):
    return [x for x in batch if x is not None]
