"""Header checks for bank A exports."""
EXPECTED = ['ref', 'date', 'account', 'amount', 'currency']


def header_ok(header):
    return [h.strip() for h in header] == EXPECTED
