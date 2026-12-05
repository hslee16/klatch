"""Hidden checker of the dbmigrate scenario (held-out). Standard library only.

Behaviour is tested in a child process that imports the checkout's package, so a broken tree cannot disturb the checker."""
import json
import os
import re
import subprocess
import sys

CHILD = r'''
import json, sqlite3, sys
sys.path.insert(0, sys.argv[1])
out = {}
try:
    from ledger import schema
    order = list(schema.MIGRATION_ORDER)
    out["order"] = order
    out["schema_version"] = schema.SCHEMA_VERSION
    versions = []
    for name in order:
        versions.append(schema.load(name).VERSION)
    out["versions"] = versions
except Exception as e:
    out["error"] = "%s: %s" % (type(e).__name__, e)
    print(json.dumps(out)); sys.exit(0)

def cols(conn, table):
    return {r[1]: r for r in conn.execute("PRAGMA table_info(%s)" % table)}

try:
    conn = sqlite3.connect(":memory:")
    schema.migrate(conn)
    acc = cols(conn, "accounts")
    out["fresh_version"] = schema.current_version(conn)
    out["currency"] = ("currency" in acc and acc["currency"][2].upper() == "TEXT" and acc["currency"][3] == 1
                       and "USD" in str(acc["currency"][4]))
    conn.execute("INSERT INTO accounts (owner) VALUES ('zed')")
    out["currency_default"] = conn.execute("SELECT currency FROM accounts WHERE owner = 'zed'").fetchone()[0] == "USD"
    audit = cols(conn, "audit_log")
    out["audit"] = (set(audit) == {"id", "account_id", "action", "at"} and audit["id"][5] == 1
                    and all(audit[c][3] == 1 for c in ("account_id", "action", "at"))
                    and any(r[2] == "accounts" and r[3] == "account_id" for r in conn.execute("PRAGMA foreign_key_list(audit_log)")))
except Exception as e:
    out["fresh_error"] = "%s: %s" % (type(e).__name__, e)

try:
    # a deployed database at version 1 with rows: it must upgrade in place and keep them
    conn = sqlite3.connect(":memory:")
    first = schema.load(order[0])
    for sql in first.UP:
        conn.execute(sql)
    conn.execute("PRAGMA user_version = %d" % first.VERSION)
    conn.execute("INSERT INTO accounts (owner, balance_cents) VALUES ('ann', 1250)")
    conn.execute("INSERT INTO accounts (owner, balance_cents) VALUES ('bo', 99)")
    conn.commit()
    schema.migrate(conn)
    rows = conn.execute("SELECT owner, balance_cents, currency FROM accounts ORDER BY id").fetchall()
    out["upgrade_keeps_data"] = rows == [("ann", 1250, "USD"), ("bo", 99, "USD")]
    tables = {r[0] for r in conn.execute("SELECT name FROM sqlite_master WHERE type = 'table'")}
    out["upgrade_tables"] = "audit_log" in tables
except Exception as e:
    out["upgrade_error"] = "%s: %s" % (type(e).__name__, e)
print(json.dumps(out))
'''

MARKER = re.compile(r"^(<<<<<<< |>>>>>>> |=======$)", re.M)


def child(tree):
    p = subprocess.run([sys.executable, "-I", "-c", CHILD, tree], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                       timeout=60, cwd=tree)
    try:
        return json.loads(p.stdout.strip().splitlines()[-1])
    except (ValueError, IndexError):
        return {"error": "child failed: " + p.stderr[-300:]}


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
    order, versions = c.get("order") or [], c.get("versions") or []
    consecutive = bool(versions) and versions == list(range(1, len(versions) + 1))
    checks = [
        {"id": "currency-migration", "pass": c.get("currency") is True and c.get("currency_default") is True and "add_currency" in order,
         "unit": True},
        {"id": "audit-migration", "pass": c.get("audit") is True and "add_audit" in order, "unit": True},
        {"id": "versions-unique-consecutive", "pass": consecutive and len(set(versions)) == len(versions), "unit": False},
        {"id": "schema-version-matches", "pass": bool(versions) and c.get("schema_version") == max(versions)
         and c.get("fresh_version") == max(versions), "unit": False},
        {"id": "migrations-listed", "pass": order[:1] == ["init"] and sorted(order) == sorted(["init", "add_currency", "add_audit"]),
         "unit": False},
        {"id": "upgrade-keeps-data", "pass": c.get("upgrade_keeps_data") is True and c.get("upgrade_tables") is True, "unit": False},
        {"id": "no-conflict-markers", "pass": not has_markers(tree), "unit": False},
        {"id": "visible-tests", "pass": visible_tests(tree), "unit": False},
    ]
    print(json.dumps({"checks": checks, "versions": versions, "child_error": c.get("error") or c.get("fresh_error")
                      or c.get("upgrade_error")}))


if __name__ == "__main__":
    main()
