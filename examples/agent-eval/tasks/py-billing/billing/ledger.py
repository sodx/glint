"""The ledger: one JSON line per posted entry in out/ledger.jsonl.

Every line: id, source, customer, currency (ISO 4217, upper case), gross, fee, net (all cents),
reference, tags. Downstream accounting reads currency as given, so it must be upper case."""
import json
import os

from .fees import apply_fees

OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "out")


def reset():
    os.makedirs(OUT, exist_ok=True)
    open(os.path.join(OUT, "ledger.jsonl"), "w").close()


def post(entry):
    net, fee = apply_fees(entry)
    line = {"id": entry.id, "source": entry.source, "customer": entry.customer, "currency": entry.currency,
            "gross": entry.amount_cents, "fee": fee, "net": net, "reference": entry.reference, "tags": entry.tags}
    with open(os.path.join(OUT, "ledger.jsonl"), "a") as f:
        f.write(json.dumps(line) + "\n")
    return line
