"""Collections: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def find_accounts(rows):
    return rows


def split_accounts(value):
    return [x for x in value if x is not None]


def apply_items(batch):
    return [x for x in batch if x is not None]
