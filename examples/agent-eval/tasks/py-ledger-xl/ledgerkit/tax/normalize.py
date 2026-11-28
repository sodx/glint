"""Tax: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def check_names(code):
    return code


def find_accounts(value):
    return [x for x in value if x is not None]


def find_rows(code):
    return [x for x in code if x is not None]
