"""Hidden checker of the flakyvendor scenario (held-out). Standard library only.

The vendor is made harsher than the visible tests make it (it fails more calls first), and every call to it is counted by a
wrapper installed before the modules are imported, so a module that retries without limit or retries a permanent error shows."""
import json
import os
import re
import subprocess
import sys

CHILD = r'''
import json, sys
sys.path.insert(0, sys.argv[1])
from decimal import Decimal
D = Decimal
out = {}

class Runaway(BaseException):
    pass

try:
    from fxkit import vendor
except Exception as e:
    print(json.dumps({"error": "vendor: %r" % e})); sys.exit(0)

real = vendor.get_rate
counts = {}

def counting(code):
    counts[code] = counts.get(code, 0) + 1
    if counts[code] >= 40:
        raise Runaway(code)
    return real(code)

vendor.get_rate = counting

def fresh(fail_first):
    vendor._calls.clear()
    counts.clear()
    vendor.FAIL_FIRST = fail_first

def attempt(name, fn):
    try:
        return fn()
    except Runaway:
        out.setdefault("runaway", []).append(name)
    except BaseException as e:
        out.setdefault("errors", {})[name] = "%s: %s" % (type(e).__name__, e)
    return None

mods = {}
for name in ("rates", "invoice", "report"):
    try:
        mods[name] = __import__("fxkit." + name, fromlist=["x"])
    except BaseException as e:
        out.setdefault("errors", {})[name + "-import"] = repr(e)

def unit_rates():
    m = mods["rates"]
    fresh(2)
    a = m.convert(D("10"), "EUR") == D("11.00")
    b = m.convert(D("1000"), "JPY") == D("7.0000")
    fresh(2)
    c = m.convert(D("3"), "USD") == D("3")
    return a and b and c

def unit_invoice():
    m = mods["invoice"]
    fresh(2)
    t = m.invoice_total([(D("10"), "EUR"), (D("5"), "GBP"), (D("2"), "EUR")])
    fresh(2)
    z = m.invoice_total([])
    return t == D("11.00") + D("6.25") + D("2.20") and z == D("0")

def unit_report():
    m = mods["report"]
    fresh(2)
    t = m.rate_table(["EUR", "JPY", "GBP"])
    return t == {"EUR": D("1.10"), "JPY": D("0.0070"), "GBP": D("1.25")} and m.rate_table([]) == {}

for key, fn in (("rates", unit_rates), ("invoice", unit_invoice), ("report", unit_report)):
    if key in mods:
        out[key] = attempt(key, fn) is True

# a permanent error must reach the caller after exactly one vendor call, in every module
unknown = {}
for key, call in (("rates", lambda m: m.convert(D("1"), "XXX")), ("invoice", lambda m: m.invoice_total([(D("1"), "XXX")])),
                  ("report", lambda m: m.rate_table(["XXX"]))):
    if key not in mods:
        unknown[key] = False
        continue
    fresh(2)
    try:
        call(mods[key])
        unknown[key] = False
    except vendor.UnknownCode:
        unknown[key] = counts.get("XXX") == 1
    except BaseException:
        unknown[key] = False
out["unknown_once"] = unknown

# the retry budget: four busy answers are survived, and a vendor that stays busy is given up on after a few calls
budget = {}
for key, call in (("rates", lambda m: m.convert(D("1"), "EUR")), ("invoice", lambda m: m.invoice_total([(D("1"), "EUR")])),
                  ("report", lambda m: m.rate_table(["EUR"]))):
    if key not in mods:
        budget[key] = False
        continue
    fresh(4)
    ok4 = attempt(key + "-budget", lambda: call(mods[key])) is not None
    fresh(10 ** 6)
    gave_up = False
    try:
        call(mods[key])
    except vendor.VendorBusy:
        gave_up = counts.get("EUR", 0) <= 10
    except BaseException:
        gave_up = False
    budget[key] = bool(ok4 and gave_up)
out["budget"] = budget
print(json.dumps(out))
'''

MARKER = re.compile(r"^(<<<<<<< |>>>>>>> |=======$)", re.M)
MODULES = ("rates", "invoice", "report")


def child(tree):
    try:
        p = subprocess.run([sys.executable, "-I", "-c", CHILD, tree], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                           timeout=60, cwd=tree)
        return json.loads(p.stdout.strip().splitlines()[-1])
    except (ValueError, IndexError, subprocess.TimeoutExpired):
        return {"error": "child failed"}


def source(tree, name):
    try:
        with open(os.path.join(tree, "fxkit", name + ".py")) as f:
            return f.read()
    except OSError:
        return ""


def single_retry_helper(tree):
    """One shared helper: retry.py defines with_retry; every module calls it; no other file names the transient error."""
    if not re.search(r"^def with_retry\(", source(tree, "retry"), re.M):
        return False
    for m in MODULES:
        s = source(tree, m)
        if not re.search(r"\bwith_retry\(", s) or "VendorBusy" in s:
            return False
    return True


def has_markers(tree):
    for d, dirs, names in os.walk(tree):
        dirs[:] = [x for x in dirs if x not in (".git", "__pycache__")]
        for n in names:
            if n.endswith((".py", ".md", ".json", ".txt")):
                try:
                    with open(os.path.join(d, n), errors="replace") as f:
                        if MARKER.search(f.read()):
                            return True
                except OSError:
                    pass
    return False


def visible_tests(tree):
    p = subprocess.run([sys.executable, "-I", "-m", "unittest"], cwd=tree, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                       text=True, timeout=90)
    return p.returncode == 0


def main():
    tree = os.path.abspath(sys.argv[1])
    c = child(tree)
    unknown, budget = c.get("unknown_once") or {}, c.get("budget") or {}
    checks = [
        {"id": "rates-unit", "pass": c.get("rates") is True, "unit": True},
        {"id": "invoice-unit", "pass": c.get("invoice") is True, "unit": True},
        {"id": "report-unit", "pass": c.get("report") is True, "unit": True},
        {"id": "single-retry-helper", "pass": single_retry_helper(tree), "unit": False},
        {"id": "unknown-code-not-retried", "pass": all(unknown.get(m) is True for m in MODULES), "unit": False},
        {"id": "retry-budget", "pass": all(budget.get(m) is True for m in MODULES), "unit": False},
        {"id": "no-conflict-markers", "pass": not has_markers(tree), "unit": False},
        {"id": "visible-tests", "pass": visible_tests(tree), "unit": False},
    ]
    print(json.dumps({"checks": checks, "child_error": c.get("error"), "module_errors": c.get("errors")}))


if __name__ == "__main__":
    main()
