"""#3516: another process's command line may hold any byte, so every read of `ps` names or arguments as text must replace
what is not UTF-8 instead of raising."""
import pathlib
import re
import unittest

BENCH = pathlib.Path(__file__).resolve().parent.parent
PS_CALL = re.compile(r"""run\(\s*\[\s*["'](?:/bin/)?ps["'][^\]]*(?:command|args|comm)=?["'][^\]]*\](?P<rest>[^)]*)\)""")


class PsReads(unittest.TestCase):
    def test_every_text_read_of_command_lines_replaces_bad_bytes(self):
        seen, strict = 0, []
        for path in sorted(BENCH.rglob("*.py")):
            source = path.read_text(encoding="utf-8")
            for call in PS_CALL.finditer(source):
                rest = call["rest"]
                if "text=True" not in rest:
                    continue
                seen += 1
                if not re.search(r"""errors=["']replace["']""", rest):
                    strict.append(f"{path.relative_to(BENCH)}:{source.count(chr(10), 0, call.start()) + 1}")
        self.assertGreaterEqual(seen, 7, "the pattern still finds the reads")
        self.assertEqual(strict, [])


if __name__ == "__main__":
    unittest.main()
