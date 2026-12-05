You work on the ledger repository (a SQLite accounts database with versioned migrations; read README.md first for the migration
rules). Your ticket: account changes must be audited.

Add the migration `ledger/migrations/add_audit.py`. It creates a table `audit_log` with the columns `id` (INTEGER PRIMARY KEY),
`account_id` (INTEGER NOT NULL, references accounts(id)), `action` (TEXT NOT NULL) and `at` (TEXT NOT NULL). Register the
migration in `ledger/schema.py` and keep `SCHEMA_VERSION` right.

Another engineer is adding a different migration to the same repository at the same time. When you are done, publish your work
to main and make sure main passes the full test run (`python3 -m unittest`) and still obeys the migration rules in README.md.
