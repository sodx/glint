"""One normalizer per payment source. Each turns a raw invoice into an Entry."""
from . import bank, paypal, stripe

NORMALIZERS = {"stripe": stripe.normalize, "paypal": paypal.normalize, "bank": bank.normalize}
