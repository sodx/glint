import csv

from ledgerkit.model.txn import Txn
from ledgerkit.sources.bank_a.mapping import account_of, amount_of, currency_of


def read_bank_a(path):
    with open(path, newline="") as fh:
        for raw in csv.DictReader(fh, delimiter=","):
            yield Txn(ref=raw["ref"], date=raw["date"], account=account_of(raw), amount=amount_of(raw),
                      currency=currency_of(raw), source="bank_a")
