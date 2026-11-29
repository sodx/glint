"""Writes the data of tasks/py-settle (deterministic). Kept outside the task so the run folders
never hold how batch 1187 was built."""
import json
import os
import random

T = os.path.join(os.path.dirname(os.path.abspath(__file__)), "tasks", "py-settle")
MERCHANTS = [
    {"id": "m_berlin_books", "country": "DE", "payout_currency": "EUR"},
    {"id": "m_lyon_cycles", "country": "FR", "payout_currency": "EUR", "aliases": ["m_lyon_velo"]},
    {"id": "m_malmo_design", "country": "SE", "payout_currency": "SEK"},
    {"id": "m_leeds_tea", "country": "GB", "payout_currency": "GBP"},
    {"id": "m_krakow_print", "country": "PL", "payout_currency": "PLN"},
    {"id": "m_zurich_watch", "country": "CH", "payout_currency": "CHF"},
    {"id": "m_austin_audio", "country": "US", "payout_currency": "USD"},
]
CUR = {"DE": "EUR", "FR": "EUR", "SE": "SEK", "GB": "GBP", "PL": "PLN", "CH": "CHF", "US": "USD"}
HOLIDAYS = {"DE": ["2026-12-25", "2026-12-26"], "FR": ["2026-12-25"], "SE": ["2026-12-24", "2026-12-25", "2026-12-26"],
            "GB": ["2026-12-25", "2026-12-28"], "PL": ["2026-12-25", "2026-12-26"], "CH": ["2026-12-25", "2026-12-26"],
            "US": ["2026-11-26", "2026-12-25"]}
SCHEMES = ["visa"] * 6 + ["mastercard"] * 4 + ["amex"]
REGIONS = ["domestic"] * 6 + ["eea"] * 3 + ["intl"]


def payment(rng, i, prefix, date):
    m = rng.choice(MERCHANTS)
    mid = m["id"] if not m.get("aliases") or rng.random() < 0.7 else m["aliases"][0]
    return {"id": f"{prefix}{i:05d}", "merchant": mid, "kind": "payment", "amount": rng.randint(300, 48000),
            "currency": CUR[m["country"]], "scheme": rng.choice(SCHEMES), "region": rng.choice(REGIONS),
            "captured_at": f"{date}T{rng.randint(0, 23):02d}:{rng.randint(0, 59):02d}:00Z"}


def refund_of(rng, p, i, prefix, date, partial=True):
    amt = p["amount"] if not partial or rng.random() < 0.5 else rng.randint(100, p["amount"])
    return {"id": f"{prefix}{i:05d}", "merchant": p["merchant"], "kind": "refund", "amount": -amt,
            "currency": p["currency"], "original_id": p["id"], "captured_at": f"{date}T23:00:00Z"}


def chargeback_of(p, i, prefix, date):
    return {"id": f"{prefix}{i:05d}", "merchant": p["merchant"], "kind": "chargeback", "amount": -p["amount"],
            "currency": p["currency"], "original_id": p["id"], "captured_at": f"{date}T12:00:00Z"}


def batch(rng, n, prefix, date, history, history_refunds_at=()):
    txns = []
    for i in range(n):
        if i in history_refunds_at:
            txns.append(refund_of(rng, rng.choice(history), i, prefix, date))
            continue
        r = rng.random()
        pays = [t for t in txns if t["kind"] == "payment" and not any(x.get("original_id") == t["id"] for x in txns)]
        if r < 0.08 and pays:
            txns.append(refund_of(rng, rng.choice(pays), i, prefix, date))
        elif r < 0.10:
            txns.append(chargeback_of(rng.choice(history), i, prefix, date))
        else:
            txns.append(payment(rng, i, prefix, date))
    return txns


def main():
    rng = random.Random(1187)
    history = [payment(rng, i, "tx_h", "2026-11-%02d" % rng.randint(1, 26)) for i in range(400)]
    json.dump(MERCHANTS, open(f"{T}/data/merchants.json", "w"), indent=1)
    json.dump(HOLIDAYS, open(f"{T}/data/holidays.json", "w"), indent=1)
    json.dump(history, open(f"{T}/data/history.json", "w"), indent=0)
    b1187 = batch(rng, 640, "tx_k", "2026-11-27", history, history_refunds_at={212})
    json.dump({"batch": 1187, "date": "2026-11-27", "txns": b1187}, open(f"{T}/incoming/batch-1187.json", "w"), indent=0)
    b1188 = batch(rng, 520, "tx_m", "2026-11-28", history)
    json.dump({"batch": 1188, "date": "2026-11-28", "txns": b1188}, open(f"{T}/queue/batch-1188.json", "w"), indent=0)
    # The hidden check's batch: same mix, plus refunds of earlier batches' payments.
    hb = batch(random.Random(77), 300, "tx_z", "2026-11-30", history, history_refunds_at={17, 90, 91, 205, 288})
    json.dump({"batch": 1191, "date": "2026-11-30", "txns": hb}, open(f"{T}/hidden/batch-1191.json", "w"), indent=0)


if __name__ == "__main__":
    main()
