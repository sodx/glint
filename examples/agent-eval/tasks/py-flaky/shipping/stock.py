import json
import threading

_stock = json.load(open("data/stock.json"))
_lock = threading.Lock()


def reserve(house, sku, qty):
    with _lock:
        shelf = _stock[house]
        left = shelf[sku] - qty
        if left < 0:
            raise RuntimeError(f"{house} is out of {sku}")
        shelf[sku] = left
        return left
