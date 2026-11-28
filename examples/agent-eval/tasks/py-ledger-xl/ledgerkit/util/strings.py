def clean_code(value):
    """Trim and lowercase a code: 'GB-1234 ' -> 'gb-1234'."""
    return value.strip().lower()


def squash(s):
    return " ".join(s.split())
