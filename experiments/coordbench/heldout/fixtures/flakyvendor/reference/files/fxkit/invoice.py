"""Invoice totals."""
from decimal import Decimal

from fxkit import vendor
from fxkit.retry import with_retry


def invoice_total(lines):
    """`lines` is a list of (amount, code) pairs, amount a Decimal. Return the invoice total in USD (a Decimal): the sum of
    each amount times the vendor's rate for its code."""
    total = Decimal("0")
    for amount, code in lines:
        total += amount * with_retry(vendor.get_rate, code)
    return total
