"""Settlement: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def find_entries(code):
    return code


def find_accounts(code):
    return [x for x in code if x is not None]


def collect_entries(code):
    return [x for x in code if x is not None]
