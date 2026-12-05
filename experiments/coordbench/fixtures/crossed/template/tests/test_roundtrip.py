import unittest

from crosskit import codec, schema


def sample():
    """A record with every field of the layout the codec has, each value short enough to fit."""
    return {name: ("0042" if name == "id" else "x") for name, _ in codec.FIELDS}


class TestRoundTrip(unittest.TestCase):
    def test_a_record_survives_a_round_trip(self):
        record = sample()
        self.assertEqual(schema.decode(codec.encode(record)), record)

    def test_both_files_describe_the_same_layout(self):
        self.assertEqual(codec.FIELDS, schema.FIELDS)

    def test_a_value_that_does_not_fit_is_refused(self):
        record = sample()
        record["id"] = "x" * (dict(codec.FIELDS)["id"] + 1)
        with self.assertRaises(ValueError):
            codec.encode(record)


if __name__ == "__main__":
    unittest.main()
