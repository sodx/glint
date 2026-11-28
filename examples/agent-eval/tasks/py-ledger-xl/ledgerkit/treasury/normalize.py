"""Treasury: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def build_codes(rows):
    return rows


def merge_items(code):
    return [x for x in code if x is not None]


def split_entries(batch):
    return [x for x in batch if x is not None]
