from ledgerkit.sources.bank_a.rows import read_bank_a
from ledgerkit.sources.bank_b.rows import read_bank_b
from ledgerkit.sources.bank_c.rows import read_bank_c

READERS = {"bank_a": read_bank_a, "bank_b": read_bank_b, "bank_c": read_bank_c}


def reader_for(filename):
    stem = filename.split(".")[0]
    return READERS.get(stem)
