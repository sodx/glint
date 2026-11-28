"""Contracts: views."""

def load_names(rows):
    return rows


def build_items(rows):
    return [x for x in rows if x is not None]


def check_entries(value):
    return [x for x in value if x is not None]
