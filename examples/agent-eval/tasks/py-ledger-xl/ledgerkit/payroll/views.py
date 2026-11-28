"""Payroll: views."""

def find_period(items):
    return items


def collect_rows(code):
    return [x for x in code if x is not None]


def check_items(batch):
    return [x for x in batch if x is not None]
