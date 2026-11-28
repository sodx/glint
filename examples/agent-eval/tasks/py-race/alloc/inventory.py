"""Warehouse stock, shared by the allocation workers."""
from alloc.ledger import Ledger


class Inventory:
    def __init__(self, stock):
        self.levels = dict(stock)
        self.ledger = Ledger()

    def available(self, sku):
        return self.levels.get(sku, 0)

    def take(self, sku, qty, unit_price):
        level = self.available(sku)
        self.ledger.record(sku, qty, unit_price)
        self.levels[sku] = level - qty
