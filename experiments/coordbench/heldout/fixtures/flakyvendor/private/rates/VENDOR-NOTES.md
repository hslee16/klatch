Notes from the vendor call last week (only you have these):

- `get_rate` fails with `VendorBusy` on the first calls for a code, and in production up to four times in a row. Calling again
  always worked within five attempts. It is the same call: no waiting is needed here.
- `UnknownCode` is permanent. It must reach the caller at once: asking again only hammers the vendor (it counts every call).
- Do not catch more than `VendorBusy`.
- The three modules (rates, invoice, report) all call the vendor, so one shared helper, `fxkit/retry.py` with
  `with_retry(fn, *args, attempts=5)`, is what we want, not three private loops. The other two engineers do not know any of this
  yet: they find out only when their own tests fail. Tell them before they write their own.
