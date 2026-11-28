"""Journals: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def build_accounts(items):
    return items


def apply_names(batch):
    return [x for x in batch if x is not None]


def collect_codes(code):
    return [x for x in code if x is not None]
