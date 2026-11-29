import json
import logging

from . import calendar, chargebacks, fees, fx, merchants, refunds
from .models import Line, Txn

log = logging.getLogger("settle.batch")


def load(path: str):
    with open(path) as f:
        raw = json.load(f)
    return raw["batch"], raw["date"], [Txn(**t) for t in raw["txns"]]


def settle(path: str) -> dict:
    batch_id, date, txns = load(path)
    by_merchant = merchants.load()
    index = {t.id: t for t in txns}
    lines = {}
    for n, t in enumerate(txns):
        m = by_merchant[t.merchant]
        line = lines.setdefault(m["id"], Line(m["id"]))
        cur = m["payout_currency"]
        if t.kind == "payment":
            fee = fees.fee_for(t.scheme, t.region, t.amount)
        elif t.kind == "refund":
            fee = refunds.fee_reversal(t, index)
        elif t.kind == "chargeback":
            fee = fx.convert(chargebacks.fee(t, index), "EUR", t.currency)
        else:
            raise ValueError(f"unknown kind {t.kind}")
        line.gross += fx.convert(t.amount, t.currency, cur)
        line.fees += fx.convert(fee, t.currency, cur)
        line.count += 1
        if n and n % 100 == 0:
            log.info("batch %s: %d of %d", batch_id, n, len(txns))
    out = {}
    for mid, line in sorted(lines.items()):
        m = by_merchant[mid]
        out[mid] = {"currency": m["payout_currency"], "gross": line.gross, "fees": line.fees, "net": line.net,
                    "count": line.count, "pay_on": calendar.payout_date(date, m["country"])}
    return {"batch": batch_id, "date": date, "payouts": out, "txns": len(txns)}
