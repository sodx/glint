"""First and last day of a statement month."""
import calendar
import datetime


def bounds(year, month):
    first = datetime.date(year, month, 1)
    last = first.replace(day=calendar.monthrange(year, month)[1])
    return first, last
