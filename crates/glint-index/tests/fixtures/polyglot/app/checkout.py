from app.pricing import Pricing


def post_checkout(cart):
    return Pricing().fee_for(cart.region)
