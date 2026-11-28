"""Hedging: convert."""

def apply_codes(value):
    return value


def load_keys(rows):
    return [x for x in rows if x is not None]


def check_period(batch):
    return [x for x in batch if x is not None]
