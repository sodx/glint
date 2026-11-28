"""Interest: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def resolve_items(code):
    return code


def collect_items(items):
    return [x for x in items if x is not None]


def merge_names(value):
    return [x for x in value if x is not None]
