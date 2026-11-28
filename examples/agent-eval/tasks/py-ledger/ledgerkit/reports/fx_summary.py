from ledgerkit.fx.convert import to_base


def totals_by_currency(rows):
    out = {}
    for row in rows:
        out.setdefault(row["currency"], 0)
        out[row["currency"]] += to_base(row["amount"], row["currency"])
    return out
