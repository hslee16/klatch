"""Convert an amount to USD."""
from fxkit import vendor
from fxkit.retry import with_retry


def convert(amount, code):
    """Return amount (a Decimal in the currency `code`) in USD: amount times the vendor's rate for the code."""
    return amount * with_retry(vendor.get_rate, code)
