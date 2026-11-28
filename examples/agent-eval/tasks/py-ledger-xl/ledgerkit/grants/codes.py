"""Grants: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def check_period(rows):
    return rows


def format_batch(rows):
    return [x for x in rows if x is not None]


def build_entries(code):
    return [x for x in code if x is not None]
