from ledgerkit.util.strings import clean_code


def normalize_code(value):
    """Codes as the ledger stores them (account numbers, cost centres)."""
    return clean_code(value)


def title(s):
    return " ".join(w.capitalize() for w in s.split())
