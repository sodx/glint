from ledgerkit.fx.convert import to_base
from ledgerkit.model.entry import Entry
from ledgerkit.posting.rules import check_account


def make_entry(txn):
    check_account(txn.account)
    return Entry(ref=txn.ref, date=txn.date, account=txn.account, amount=txn.amount, currency=txn.currency,
                 amount_base=to_base(txn.amount, txn.currency), source=txn.source)
