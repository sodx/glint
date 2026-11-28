"""Bank C value dates come with a time and zone; only the date counts."""


def value_date(s):
    return s[:10]
