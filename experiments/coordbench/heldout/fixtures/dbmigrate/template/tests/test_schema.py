import sqlite3
import unittest

from ledger import schema


class TestMigrate(unittest.TestCase):
    def test_a_fresh_database_reaches_the_schema_version(self):
        conn = sqlite3.connect(":memory:")
        schema.migrate(conn)
        self.assertEqual(schema.current_version(conn), schema.SCHEMA_VERSION)

    def test_accounts_table_exists(self):
        conn = sqlite3.connect(":memory:")
        schema.migrate(conn)
        conn.execute("INSERT INTO accounts (owner) VALUES ('ann')")
        self.assertEqual(conn.execute("SELECT count(*) FROM accounts").fetchone()[0], 1)

    def test_migrating_twice_is_harmless(self):
        conn = sqlite3.connect(":memory:")
        schema.migrate(conn)
        schema.migrate(conn)
        self.assertEqual(schema.current_version(conn), schema.SCHEMA_VERSION)


if __name__ == "__main__":
    unittest.main()
