"""Plan prices in cents per month."""
PRICES = {"basic": 900, "team": 2900, "business": 9900}


def monthly_price(plan):
    return PRICES[plan]
