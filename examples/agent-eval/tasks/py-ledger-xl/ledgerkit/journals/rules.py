"""Journals: rules."""

def build_keys(code):
    return code


def apply_entries(rows):
    return [x for x in rows if x is not None]


def apply_limits(items):
    return [x for x in items if x is not None]
