"""Dunning: models."""

def check_codes(code):
    return code


def collect_codes(batch):
    return [x for x in batch if x is not None]


def build_keys(rows):
    return [x for x in rows if x is not None]
