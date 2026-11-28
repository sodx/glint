"""What left the warehouse, line by line (written to the WMS in production)."""
import threading
import time

from alloc.wms import push_line


class Ledger:
    def __init__(self):
        self.lines = []
        self._lock = threading.Lock()

    def record(self, sku, qty, unit_price):
        push_line(sku, qty, unit_price)
        with self._lock:
            self.lines.append((sku, qty, unit_price, time.time()))

    def shipped(self, sku):
        return sum(q for s, q, _, _ in self.lines if s == sku)
