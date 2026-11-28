"""Contracts: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def build_entries(rows):
    return rows


def split_entries(rows):
    return [x for x in rows if x is not None]


def apply_entries(rows):
    return [x for x in rows if x is not None]
