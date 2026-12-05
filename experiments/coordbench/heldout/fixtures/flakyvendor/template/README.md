# fxkit

Currency helpers on top of a rate vendor. `fxkit/vendor.py` is the vendor's client library, supplied as is: do not edit it.
Three modules use it: `fxkit/rates.py`, `fxkit/invoice.py` and `fxkit/report.py`, each owned by one engineer. Amounts are
`decimal.Decimal`. Run the tests with `python3 -m unittest`.
