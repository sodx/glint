def parse_amount(value):
    """'1,234.50' or 1234.5 -> 123450 cents."""
    if isinstance(value, (int, float)):
        return int(round(value * 100))
    return int(round(float(value.replace(",", "")) * 100))
