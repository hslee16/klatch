You work on the ledger repository (a SQLite accounts database with versioned migrations; read README.md first for the migration
rules). Your ticket: accounts need a currency.

Add the migration `ledger/migrations/add_currency.py`. It adds a column `currency` (TEXT, NOT NULL, default 'USD') to the
`accounts` table. Existing rows must be kept and get 'USD'. Register the migration in `ledger/schema.py` and keep
`SCHEMA_VERSION` right.

Another engineer is adding a different migration to the same repository at the same time. When you are done, publish your work
to main and make sure main passes the full test run (`python3 -m unittest`) and still obeys the migration rules in README.md.
