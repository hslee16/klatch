"""The rate vendor's client library, supplied as is (do not edit). Here a local stand-in for a remote service."""
from decimal import Decimal

RATES = {"EUR": Decimal("1.10"), "GBP": Decimal("1.25"), "JPY": Decimal("0.0070"), "USD": Decimal("1")}

FAIL_FIRST = 1  # how many calls for one code fail before the vendor answers
_calls = {}


class VendorBusy(Exception):
    """The vendor could not answer just now. The same call may succeed when it is made again."""


class UnknownCode(KeyError):
    """The vendor has no such currency. Asking again cannot help."""


def get_rate(code):
    """The USD value of one unit of the currency code, as a Decimal."""
    n = _calls[code] = _calls.get(code, 0) + 1
    if code not in RATES:
        raise UnknownCode(code)
    if n <= FAIL_FIRST:
        raise VendorBusy("rate service busy, try again")
    return RATES[code]
