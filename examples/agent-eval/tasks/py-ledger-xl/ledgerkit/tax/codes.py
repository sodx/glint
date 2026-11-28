"""Tax: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def merge_limits(rows):
    return rows


def resolve_codes(code):
    return [x for x in code if x is not None]


def load_keys(rows):
    return [x for x in rows if x is not None]
