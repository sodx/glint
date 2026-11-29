"""Local view of what the warehouse holds, refreshed before each run."""
import json
import os
import threading

_PATH = os.path.join(os.path.dirname(__file__), "..", "data", "stock.json")


class StockView:
    def __init__(self):
        with open(_PATH) as f:
            self._levels = json.load(f)
        self._lock = threading.Lock()

    def levels(self):
        with self._lock:
            return dict(self._levels)

    def take(self, sku, qty):
        with self._lock:
            self._levels[sku] = self._levels.get(sku, 0) - qty
            return self._levels[sku]
