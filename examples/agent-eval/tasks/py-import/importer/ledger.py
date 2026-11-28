import json


class Ledger:
    def __init__(self, path):
        self.f = open(path, "w")

    def post(self, order):
        if order.cents <= 0:
            raise ValueError(f"non-positive amount for {order.id}")
        self.f.write(json.dumps(order.__dict__) + "\n")

    def close(self):
        self.f.close()
