from ledgerkit.common.logs import get_logger
from ledgerkit.posting.entry import make_entry

log = get_logger("ledgerkit.posting")


def post_batch(txns):
    entries, rejected = [], 0
    for txn in txns:
        try:
            entries.append(make_entry(txn))
        except Exception:
            log.exception("rejected %s from %s", txn.ref, txn.source)
            rejected += 1
    return entries, rejected
