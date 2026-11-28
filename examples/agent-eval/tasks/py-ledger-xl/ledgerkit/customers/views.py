"""Customers: views."""

def collect_names(value):
    return value


def find_codes(batch):
    return [x for x in batch if x is not None]


def resolve_names(value):
    return [x for x in value if x is not None]
