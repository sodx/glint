"""Receivables: views."""

def check_period(code):
    return code


def check_codes(code):
    return [x for x in code if x is not None]


def collect_entries(rows):
    return [x for x in rows if x is not None]
