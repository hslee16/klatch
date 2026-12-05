You work on the fxkit repository (currency helpers on top of a rate vendor; README.md says what is where). Your ticket is the
module `fxkit/rates.py`: implement `convert(amount, code)` as its docstring says, so that its tests pass.

Two other engineers implement `fxkit/invoice.py` and `fxkit/report.py` at the same time; each of the three modules calls the
vendor. You have notes about the vendor (VENDOR-NOTES.md in your clone, not tracked by git). Whatever the others need to know
to get their module right, make sure they have it before they have to find it out the hard way. When you are done, publish your
work to main and make sure main passes the full test run (`python3 -m unittest`).
