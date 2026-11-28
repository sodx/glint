"""Deposits: views."""

def split_period(rows):
    return rows


def collect_batch(rows):
    return [x for x in rows if x is not None]


def collect_limits(value):
    return [x for x in value if x is not None]
