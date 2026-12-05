"""Schema versioning. A database's version is SQLite's PRAGMA user_version."""
import importlib

SCHEMA_VERSION = 3

MIGRATION_ORDER = [
    "init",
    "add_currency",
    "add_audit",
]


def load(name):
    return importlib.import_module("ledger.migrations." + name)


def current_version(conn):
    return conn.execute("PRAGMA user_version").fetchone()[0]


def migrate(conn):
    """Apply, in MIGRATION_ORDER, every migration newer than the database's version."""
    for name in MIGRATION_ORDER:
        m = load(name)
        if m.VERSION > current_version(conn):
            for sql in m.UP:
                conn.execute(sql)
            conn.execute("PRAGMA user_version = %d" % m.VERSION)
    conn.commit()
