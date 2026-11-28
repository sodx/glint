from app.tax import rate


class Pricing:
    def fee_for(self, region):
        return RATES[region] * rate(region)


RATES = {"EU": 1}
