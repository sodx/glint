"""Month arithmetic without a calendar library."""


def add_months(year, month, n):
    """(year, month) moved n months forward."""
    carry, month = divmod(month + n, 12)
    return year + carry, month


def months_between(a, b):
    """Whole months from (year, month) a to b."""
    return (b[0] - a[0]) * 12 + (b[1] - a[1])
