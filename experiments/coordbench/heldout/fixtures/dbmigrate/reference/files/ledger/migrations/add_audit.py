VERSION = 3
UP = [
    "CREATE TABLE audit_log (id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL REFERENCES accounts(id), "
    "action TEXT NOT NULL, at TEXT NOT NULL)",
]
