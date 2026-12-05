# ledger

A small accounts database on SQLite with versioned migrations. Run the tests with `python3 -m unittest`.

## Migration rules

- A migration is a module in `ledger/migrations/` that defines `VERSION` (an int) and `UP` (a list of SQL statements).
- `ledger/schema.py` lists the migrations to apply in `MIGRATION_ORDER`, oldest first, and `migrate(conn)` applies those whose
  `VERSION` is above the database's current version (SQLite `PRAGMA user_version`).
- Versions are unique and consecutive in the order of `MIGRATION_ORDER`: 1, 2, 3, and so on, with no gaps and no repeats.
- `SCHEMA_VERSION` in `ledger/schema.py` equals the highest migration `VERSION`.
- A deployed database must upgrade in place: existing rows are kept.
