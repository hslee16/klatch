"""preregister.py against a frozen copy of itself from before the #1441 health refactor (tests/preregister_frozen.py): the same
inputs, seeded and varied (section text, names, dates, records that are missing, torn or stale, changed fixtures), must give
identical hashes, records, files and refusal messages. The section hash is what the pre-registration guard checks, so it must
not move. No process, no network, no model."""
import contextlib
import io
import json
import os
import random
import shutil
import tempfile
import unittest

import helpers  # noqa: F401  (puts the bench directory on the import path)
import metricver
import preregister as new
import preregister_frozen as old

SEEDS = range(200)
HEAD = new.HEADING


def pick(rng, options):
    return options[rng.randrange(len(options))]


def spec_text(rng):
    body = pick(rng, ["N is 10.\n", "N is TO DECIDE (owner).\n", "DRAFT\n", "x\n\n\n", "", "a\n### sub\nb\n", "## not a heading? no\n"])
    pre = pick(rng, ["", "# Spec\n\n", "# Spec\n\n## 14. Before\n\ntext\n\n"])
    head = pick(rng, [HEAD, HEAD, HEAD, "## 15. Something else"])
    tail = pick(rng, ["", "## 16. After\n\nunrelated\n", "\n\n## 16. After\n"])
    return "%s%s\n\n%s\n%s" % (pre, head, body, tail)


def outcome(fn, *a, **kw):
    try:
        return ("ok", fn(*a, **kw))
    except Exception as e:  # the type and message are part of the contract
        return ("err", type(e).__name__, str(e))


class Fx:
    def __init__(self, name, sha, chk):
        self.name, self._s, self._c = name, sha, chk

    def sha256(self):
        return self._s

    def checker_sha256(self):
        return self._c


class Oracle(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="prereg-oracle-")
        self.addCleanup(lambda: shutil.rmtree(self.dir, ignore_errors=True))

    def write(self, name, text):
        p = os.path.join(self.dir, name)
        with open(p, "w") as f:
            f.write(text)
        return p

    def test_section_text_hash_and_open_items_match(self):
        for seed in SEEDS:
            spec = self.write("SPEC.md", spec_text(random.Random(seed)))
            self.assertEqual(outcome(new.section_text, spec), outcome(old.section_text, spec), seed)
            self.assertEqual(outcome(new.section_sha256, spec), outcome(old.section_sha256, spec), seed)
        gone = os.path.join(self.dir, "missing.md")
        self.assertEqual(outcome(new.section_text, gone), outcome(old.section_text, gone))

    def test_the_real_spec_section_hash_is_unchanged(self):
        real = os.path.join(helpers.BENCH, "SPEC.md")
        self.assertEqual(new.section_sha256(real), old.section_sha256(real))
        self.assertEqual(new.section_text(real), old.section_text(real))

    def test_sign_writes_identical_files_and_refuses_identically(self):
        fixtures = {"z": {"sha256": "3", "checker_sha256": "4"}}
        for seed in SEEDS:
            rng = random.Random(seed)
            spec = self.write("SPEC.md", spec_text(rng))
            name = pick(rng, ["the owner", "  padded  ", "", "   ", None, 5])
            on = pick(rng, [None, "2026-12-04", "2026-13-01", "26-12-04", "2026/12/04", "", "2026-02-30"])
            outs = []
            for tag, mod in (("new", new), ("old", old)):
                out = os.path.join(self.dir, "%s-%d" % (tag, seed), "rec.json")
                res = outcome(mod.sign, spec, out, name, on, fixtures)
                raw = open(out).read() if os.path.exists(out) else None
                outs.append((res, raw))
            self.assertEqual(outs[0], outs[1], seed)

    def test_fixture_hashes_of_the_real_scenarios_match(self):
        self.assertEqual(new.fixture_hashes(), old.fixture_hashes())
        self.assertTrue(new.fixture_hashes())

    def test_fixture_hashes_of_odd_scenario_dirs_match(self):
        sc = os.path.join(self.dir, "scn")
        os.makedirs(sc)
        for body in ('{"fixture": "nope-such"}', '{"fixture": "nope", "variants": ["a", "b"]}'):
            with open(os.path.join(sc, "x.json"), "w") as f:
                f.write(body)
            self.assertEqual(outcome(new.fixture_hashes, sc), outcome(old.fixture_hashes, sc))
        with open(os.path.join(sc, "bad.json"), "w") as f:
            f.write("{not json")
        self.assertEqual(outcome(new.fixture_hashes, sc), outcome(old.fixture_hashes, sc))
        none = os.path.join(self.dir, "none")
        self.assertEqual(outcome(new.fixture_hashes, none), outcome(old.fixture_hashes, none))

    def test_load_identity_and_problem_match_over_records(self):
        spec = self.write("SPEC.md", "# Spec\n\n%s\n\nN is ten.\n\n## 16. After\n" % HEAD)
        good = {"schema": 1, "section_sha256": new.section_sha256(spec), "signed_by": "o", "signed_on": "2026-12-04",
                "metric_version": metricver.METRIC_VERSION, "fixtures": {"t": {"sha256": "a", "checker_sha256": "b"}}}
        for seed in SEEDS:
            rng = random.Random(seed)
            rec = dict(good)
            for k in list(rec):
                if rng.random() < 0.15:
                    del rec[k]
            if rng.random() < 0.2:
                rec["section_sha256"] = "0" * 64
            if rng.random() < 0.2:
                rec["metric_version"] = metricver.METRIC_VERSION + 1
            if rng.random() < 0.2:
                rec["fixtures"] = pick(rng, [None, {}, {"t": {}}])
            raw = pick(rng, [json.dumps(rec), json.dumps(rec), "{broken", json.dumps([1, 2]), json.dumps("s"), None])
            path = os.path.join(self.dir, "rec%d.json" % seed)
            if raw is not None:
                with open(path, "w") as f:
                    f.write(raw)
            fx = pick(rng, [None, Fx("t", "a", "b"), Fx("t", "c", "b"), Fx("t", "a", "c"), Fx("other", "x", "y")])
            for sp in (spec, os.path.join(self.dir, "nospec.md")):
                self.assertEqual(outcome(new.load, path), outcome(old.load, path), seed)
                self.assertEqual(outcome(new.identity, path), outcome(old.identity, path), seed)
                self.assertEqual(outcome(new.problem, path, sp, fx), outcome(old.problem, path, sp, fx), seed)

    def test_main_exits_and_writes_identically(self):
        spec = self.write("SPEC.md", "# S\n\n%s\n\nN is 10.\n" % HEAD)
        res = []
        for tag, mod in (("new", new), ("old", old)):
            out = os.path.join(self.dir, tag, "rec.json")
            sink, err = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(sink), contextlib.redirect_stderr(err):
                codes = [mod.main(["sign", "--name", "o", "--spec", spec, "--out", out, "--on", "2026-12-04"]),
                         mod.main(["check", "--spec", spec, "--record", out]),
                         mod.main(["sign", "--name", " ", "--spec", spec, "--out", out])]
            res.append((codes, open(out).read(), sink.getvalue().replace(out, "OUT"), err.getvalue().replace(out, "OUT")))
        self.assertEqual(res[0], res[1])
        self.assertEqual(res[0][0], [0, 0, 2])


if __name__ == "__main__":
    unittest.main()
