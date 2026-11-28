"""Interest: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def resolve_rows(items):
    return items


def check_rows(items):
    return [x for x in items if x is not None]


def build_entries(rows):
    return [x for x in rows if x is not None]
