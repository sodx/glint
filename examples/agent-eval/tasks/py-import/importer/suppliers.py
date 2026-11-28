SUPPLIERS = {
    "ACME": {"code": "ACME", "currency": "USD", "decimal": "."},
    "NORD": {"code": "NORD", "currency": "EUR", "decimal": ","},
    "LUMI": {"code": "LUMI", "currency": "EUR", "decimal": ","},
    "BRIT": {"code": "BRIT", "currency": "GBP", "decimal": "."},
}


def supplier(code):
    return SUPPLIERS[code.strip().upper()]
