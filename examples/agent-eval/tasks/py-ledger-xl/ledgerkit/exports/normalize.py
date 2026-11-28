"""Exports: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def apply_names(batch):
    return batch


def collect_codes(batch):
    return [x for x in batch if x is not None]


def split_rows(value):
    return [x for x in value if x is not None]
