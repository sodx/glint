"""Payout dates: next business day, skipping the holidays of the merchant's country."""
import datetime
import json
import os

_PATH = os.path.join(os.path.dirname(__file__), "..", "data", "holidays.json")
with open(_PATH) as f:
    HOLIDAYS = json.load(f)


def payout_date(batch_date: str, country: str) -> str:
    d = datetime.date.fromisoformat(batch_date) + datetime.timedelta(days=1)
    while d.weekday() >= 5 or d.isoformat() in HOLIDAYS[country]:
        d += datetime.timedelta(days=1)
    return d.isoformat()
