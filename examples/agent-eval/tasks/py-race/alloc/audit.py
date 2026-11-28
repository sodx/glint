"""Stock must fall by exactly what the ledger says was shipped."""
import logging

log = logging.getLogger("alloc.audit")
log.addHandler(logging.NullHandler())
log.propagate = False


class StockMismatch(Exception):
    pass


def audit(start, inv, orders):
    problems = 0
    for sku, before in start.items():
        try:
            check_sku(sku, before, inv.available(sku), inv.ledger.shipped(sku))
        except StockMismatch:
            log.exception("audit failed for %s", sku)
            problems += 1
    return problems


def check_sku(sku, before, after, shipped):
    fell = before - after
    if fell != shipped:
        raise StockMismatch(f"{sku}: stock fell by {fell}, ledger shipped {shipped}")
