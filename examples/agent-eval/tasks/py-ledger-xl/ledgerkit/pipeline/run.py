import os

from ledgerkit.pipeline.stages import Result, collect, publish
from ledgerkit.posting.batch import post_batch


def run_all(data_dir, out_dir):
    txns = collect(data_dir)
    entries, rejected = post_batch(txns)
    publish(entries, os.path.join(out_dir, "ledger.json"))
    return Result(posted=len(entries), rejected=rejected)
