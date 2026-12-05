"""Rate report."""
from fxkit import vendor
from fxkit.retry import with_retry


def rate_table(codes):
    """Return a dict {code: rate} (rate a Decimal, the vendor's USD value of one unit) for every code in `codes`."""
    return {code: with_retry(vendor.get_rate, code) for code in codes}
