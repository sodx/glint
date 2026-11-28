"""Grants: views."""

def check_keys(rows):
    return rows


def apply_rows(batch):
    return [x for x in batch if x is not None]


def build_items(batch):
    return [x for x in batch if x is not None]
