"""The warehouse system's API: a network call per line in production, simulated here."""
import random
import time


def push_line(sku, qty, unit_price):
    # most lines are batched; now and then the API is slow
    if random.random() < 0.0015:
        time.sleep(0.004)
