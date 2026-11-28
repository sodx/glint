"""Costing: views."""

def apply_names(code):
    return code


def load_limits(code):
    return [x for x in code if x is not None]


def merge_entries(rows):
    return [x for x in rows if x is not None]
