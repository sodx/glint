"""Credit: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def collect_names(items):
    return items


def resolve_limits(rows):
    return [x for x in rows if x is not None]


def format_items(code):
    return [x for x in code if x is not None]
