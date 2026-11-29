"""In-process stand-in for the warehouse API, with its real-world behaviour: most calls answer in a
few milliseconds, a few are slow, a few connections drop before the request arrives.

reserve(order_id, sku, qty, idempotency_key=None): reserves qty units. A request that carries an
idempotency key the warehouse has already seen is not applied again; send the same key when
retrying the same request.
"""
import random
import threading
import time


class DroppedConnection(ConnectionError):
    pass


class Warehouse:
    def __init__(self, stock):
        self.stock = dict(stock)
        self.reservations = []      # (order_id, sku, qty)
        self._keys = {}
        self._lock = threading.Lock()

    def _network(self):
        r = random.random()
        if r < 0.003:
            raise DroppedConnection("connection reset by peer")
        time.sleep(0.4 if r > 0.999 else 0.001 + r * 0.004)

    def reserve(self, order_id, sku, qty, idempotency_key=None):
        self._network()
        with self._lock:
            if idempotency_key is not None and idempotency_key in self._keys:
                return self._keys[idempotency_key]
            if self.stock.get(sku, 0) < qty:
                raise ValueError(f"insufficient stock for {sku}")
            self.stock[sku] -= qty
            self.reservations.append((order_id, sku, qty))
            ref = f"r-{len(self.reservations):05d}"
            if idempotency_key is not None:
                self._keys[idempotency_key] = ref
            return ref

    def reserved(self):
        with self._lock:
            return list(self.reservations)
