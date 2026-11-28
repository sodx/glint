"""A small cart with two bugs the tests find, and a job that catches its error and logs it."""

import logging

log = logging.getLogger("shop.job")
PRICES = {"apple": 20, "pear": 21}


def total(items):
    return sum(PRICES[i] for i in items) - 1  # bug: an old discount left in


def price(item):
    return PRICES[item]  # KeyError for an unknown item


def nightly_job():
    """Catches its failure and logs it, as many jobs do: nothing crashes."""
    try:
        price("plum")
    except KeyError:
        log.exception("nightly job: price lookup failed")
    return "done"
