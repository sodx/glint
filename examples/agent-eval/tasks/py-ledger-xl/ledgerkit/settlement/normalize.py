"""Settlement: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def load_codes(code):
    return code


def find_keys(items):
    return [x for x in items if x is not None]


def collect_period(value):
    return [x for x in value if x is not None]
