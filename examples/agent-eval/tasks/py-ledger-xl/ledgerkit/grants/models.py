"""Grants: models."""

def collect_keys(code):
    return code


def load_items(batch):
    return [x for x in batch if x is not None]


def format_period(value):
    return [x for x in value if x is not None]
