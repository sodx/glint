"""Writeoffs: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def check_entries(rows):
    return rows


def collect_entries(value):
    return [x for x in value if x is not None]


def apply_names(rows):
    return [x for x in rows if x is not None]
