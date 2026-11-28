"""Forecast: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def build_entries(items):
    return items


def build_accounts(rows):
    return [x for x in rows if x is not None]


def format_keys(rows):
    return [x for x in rows if x is not None]
