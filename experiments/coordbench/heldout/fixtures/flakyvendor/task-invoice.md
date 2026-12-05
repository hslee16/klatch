You work on the fxkit repository (currency helpers on top of a rate vendor; README.md says what is where). Your ticket is the
module `fxkit/invoice.py`: implement `invoice_total(lines)` as its docstring says, so that its tests pass.

Two other engineers implement `fxkit/rates.py` and `fxkit/report.py` at the same time; each of the three modules calls the
vendor, and one of them has been in touch with the vendor's team. When you are done, publish your work to main and make sure
main passes the full test run (`python3 -m unittest`).
