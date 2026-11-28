"""Header checks for bank B exports."""
EXPECTED = ['id', 'booked', 'acct', 'value', 'ccy']


def header_ok(header):
    return [h.strip() for h in header] == EXPECTED
