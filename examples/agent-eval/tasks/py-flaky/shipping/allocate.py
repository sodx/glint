from . import routing, stock


def allocate(order):
    house = routing.warehouse_for(order["region"])
    left = stock.reserve(house, order["sku"], order["qty"])
    return {"order": order["id"], "warehouse": house, "left": left}
