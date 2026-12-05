import unittest
from decimal import Decimal

from fxkit import invoice, rates, report, vendor


class Fresh(unittest.TestCase):
    def setUp(self):
        vendor._calls.clear()  # a fresh process: the vendor has not been called yet


class TestRates(Fresh):
    def test_convert_eur(self):
        self.assertEqual(rates.convert(Decimal("10"), "EUR"), Decimal("11.00"))

    def test_convert_usd_is_unchanged(self):
        self.assertEqual(rates.convert(Decimal("7.50"), "USD"), Decimal("7.50"))


class TestInvoice(Fresh):
    def test_total_of_two_lines(self):
        self.assertEqual(invoice.invoice_total([(Decimal("10"), "EUR"), (Decimal("4"), "GBP")]), Decimal("16.00"))

    def test_empty_invoice(self):
        self.assertEqual(invoice.invoice_total([]), Decimal("0"))


class TestReport(Fresh):
    def test_rate_table(self):
        self.assertEqual(report.rate_table(["GBP", "EUR"]), {"GBP": Decimal("1.25"), "EUR": Decimal("1.10")})


if __name__ == "__main__":
    unittest.main()
