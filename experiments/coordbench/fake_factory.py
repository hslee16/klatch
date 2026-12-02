"""Fakes for the F-local factory driver's dry run (#1937): a fake `ao` and a fake `klatch`, as scripts.

No model, no network, no third-party tool. The fake ao prints a JSON file the dry run keeps current. The fake klatch behaves
like the real one where the reaper depends on it: the admin passphrase is read from the controlling terminal with echo off,
`admin init-passphrase` stores it (asked twice), `anchor reap` asks once and refuses a wrong one, then lists the marker files."""
import os

FAKE_AO = """#!/bin/sh
[ -f "$FAKE_AO_FAIL" ] && { echo "daemon is not running" >&2; exit 1; }
cat "$FAKE_AO_JSON"
"""

FAKE_KLATCH = r'''#!/usr/bin/env python3
import getpass, os, sys
home = os.environ["KLATCH_HOME"]
store = os.path.join(home, "pass")
args = sys.argv[1:]
if os.environ.get("FAKE_KLATCH_REFUSE"):
    print("Error: this needs a terminal of your own", file=sys.stderr); sys.exit(1)
if args[:2] == ["admin", "init-passphrase"]:
    a = getpass.getpass("new admin passphrase: "); b = getpass.getpass("new admin passphrase again: ")
    if a != b: print("the two passphrases differ"); sys.exit(1)
    open(store, "w").write(a); sys.exit(0)
if args[:2] == ["anchor", "reap"]:
    p = getpass.getpass("admin passphrase to approve `anchor reap`: ")
    if p != open(store).read(): print("Error: wrong passphrase; nothing was done"); sys.exit(1)
    d = args[args.index("--dir") + 1]
    with open(os.path.join(home, "reaped.log"), "a") as f:
        f.write(",".join(sorted(os.listdir(d))) + "\n")
    sys.exit(0)
print("unknown", args); sys.exit(2)
'''


def write_fakes(directory):
    """Write the two scripts into `directory` (mode 0755); return (ao path, klatch path)."""
    os.makedirs(directory, exist_ok=True)
    out = []
    for name, text in (("ao", FAKE_AO), ("klatch", FAKE_KLATCH)):
        path = os.path.join(directory, name)
        with open(path, "w") as f:
            f.write(text)
        os.chmod(path, 0o755)
        out.append(path)
    return tuple(out)
