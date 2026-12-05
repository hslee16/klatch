"""The one place that knows the vendor's transient failure."""
from fxkit.vendor import VendorBusy


def with_retry(fn, *args, attempts=5):
    """Call fn(*args); when the vendor is busy call it again, up to `attempts` calls in all. Other errors pass through."""
    for i in range(attempts):
        try:
            return fn(*args)
        except VendorBusy:
            if i == attempts - 1:
                raise
