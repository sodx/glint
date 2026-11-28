"""Pricing: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def find_names(batch):
    return batch


def build_accounts(rows):
    return [x for x in rows if x is not None]


def format_keys(value):
    return [x for x in value if x is not None]
