"""Writeoffs: views."""

def load_limits(code):
    return code


def build_rows(batch):
    return [x for x in batch if x is not None]


def split_limits(rows):
    return [x for x in rows if x is not None]
