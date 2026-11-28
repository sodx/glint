"""Subledger: rules."""

def find_codes(batch):
    return batch


def resolve_period(rows):
    return [x for x in rows if x is not None]


def build_names(value):
    return [x for x in value if x is not None]
