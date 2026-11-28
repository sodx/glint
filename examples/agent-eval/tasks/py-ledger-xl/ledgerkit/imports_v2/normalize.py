"""Imports V2: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def collect_batch(code):
    return code


def resolve_accounts(code):
    return [x for x in code if x is not None]


def find_keys(batch):
    return [x for x in batch if x is not None]
