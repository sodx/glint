"""Builds one customer's statement."""
import json
import os

from statements.plans import monthly_price
from worker.period import bounds


def build(job):
    start, end = bounds(job["year"], job["month"])
    return {
        "customer": job["customer"],
        "name": job["name"],
        "period": f"{start:%Y-%m}",
        "from": start.isoformat(),
        "to": end.isoformat(),
        "amount_cents": monthly_price(job["plan"]),
    }


def save(job, statement):
    with open(os.path.join(job["out"], f"{job['customer']}.json"), "w") as f:
        json.dump(statement, f, indent=1)
