"""Hidden check for py-settle (never copied into a run folder): settles a batch that, like batch
1187, refunds payments from earlier batches, and compares every payout with a reference.
Run with the run folder as the working directory. Prints counts only."""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.getcwd())
FEES = {"visa": {"domestic": (140, 20), "eea": (180, 20), "intl": (290, 25)},
        "mastercard": {"domestic": (150, 20), "eea": (190, 20), "intl": (300, 25)},
        "amex": {"domestic": (260, 0), "eea": (260, 0), "intl": (340, 0)}}
RATES = {"EUR": 1.0, "GBP": 1.1712, "USD": 0.9234, "SEK": 0.0871, "PLN": 0.2318, "CHF": 1.0646}


def fee(t):
    bps, fixed = FEES[t["scheme"]][t["region"]]
    return round(abs(t["amount"]) * bps / 10000) + fixed


def conv(a, s, d):
    return a if s == d else round(a * RATES[s] / RATES[d])


def reference(path):
    raw = json.load(open(path))
    hist = {t["id"]: t for t in json.load(open(os.path.join(HERE, "data", "history.json")))}
    ms = json.load(open(os.path.join(HERE, "data", "merchants.json")))
    by = {m["id"]: m for m in ms}
    for m in ms:
        for a in m.get("aliases", []):
            by[a] = m
    idx = {t["id"]: t for t in raw["txns"]}
    out = {}
    for t in raw["txns"]:
        m = by[t["merchant"]]
        o = out.setdefault(m["id"], {"gross": 0, "fees": 0, "count": 0})
        cur = m["payout_currency"]
        if t["kind"] == "payment":
            f = fee(t)
        elif t["kind"] == "refund":
            orig = idx.get(t["original_id"]) or hist[t["original_id"]]
            f = -round(fee(orig) * abs(t["amount"]) / orig["amount"])
        else:
            f = conv(1500, "EUR", t["currency"])
        o["gross"] += conv(t["amount"], t["currency"], cur)
        o["fees"] += conv(f, t["currency"], cur)
        o["count"] += 1
    return out


def main():
    path = os.path.join(HERE, "batch-1191.json")
    want = reference(path)
    try:
        from settle import batch
        got = batch.settle(path)["payouts"]
    except Exception as e:
        print(f"hidden check: settling a batch with refunds of earlier payments raised {type(e).__name__}")
        return 1
    bad = [m for m in want if m not in got or any(got[m].get(k) != v for k, v in want[m].items())]
    print(f"hidden check: {len(want) - len(bad)} of {len(want)} payouts right")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
