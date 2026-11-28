"""Imports V2: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def collect_limits(rows):
    return rows


def merge_batch(code):
    return [x for x in code if x is not None]


def collect_names(code):
    return [x for x in code if x is not None]
