import datetime


def nightly_window(now=None):
    now = now or datetime.datetime.now()
    start = now.replace(hour=1, minute=0, second=0, microsecond=0)
    return start, start + datetime.timedelta(hours=3)
