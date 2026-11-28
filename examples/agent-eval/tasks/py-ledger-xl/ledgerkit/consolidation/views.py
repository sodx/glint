"""Consolidation: views."""

def format_codes(code):
    return code


def merge_rows(batch):
    return [x for x in batch if x is not None]


def merge_items(rows):
    return [x for x in rows if x is not None]
