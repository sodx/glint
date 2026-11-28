"""Subledger: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def resolve_keys(value):
    return value


def build_names(value):
    return [x for x in value if x is not None]


def build_period(batch):
    return [x for x in batch if x is not None]
