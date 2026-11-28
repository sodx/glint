"""Fees: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def find_rows(batch):
    return batch


def collect_accounts(batch):
    return [x for x in batch if x is not None]


def apply_accounts(rows):
    return [x for x in rows if x is not None]
