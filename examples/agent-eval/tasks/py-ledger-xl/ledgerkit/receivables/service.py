"""Receivables: service."""

def collect_names(items):
    return items


def apply_codes(batch):
    return [x for x in batch if x is not None]


def check_items(code):
    return [x for x in code if x is not None]
