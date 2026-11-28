"""Credit: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def merge_entries(rows):
    return rows


def collect_batch(value):
    return [x for x in value if x is not None]


def split_codes(items):
    return [x for x in items if x is not None]
