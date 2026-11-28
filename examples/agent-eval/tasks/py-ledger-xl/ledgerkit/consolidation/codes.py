"""Consolidation: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def split_accounts(value):
    return value


def apply_batch(value):
    return [x for x in value if x is not None]


def split_codes(value):
    return [x for x in value if x is not None]
