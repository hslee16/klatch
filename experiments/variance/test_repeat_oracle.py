"""repeat.py against a frozen copy of itself from before the #1441 health refactor (repeat_frozen.py): the same scenario results,
seeded and varied (claude -p form, the agents form, missing and odd fields, failures), must give identical parsed results,
statistics, printed report and, run end to end against a fake scenario, identical output, exit code and JSON file. The scenario
is a shell one-liner that costs nothing. No network, no model."""
import contextlib
import io
import json
import os
import random
import shutil
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import repeat as new  # noqa: E402
import repeat_frozen as old  # noqa: E402

SEEDS = range(400)
ODD = [None, 0, 1, 2.5, -3, True, "x", "", [], {}, 1e9]


def pick(rng, options):
    return options[rng.randrange(len(options))]


def claude_obj(rng):
    obj = {}
    for key in ("num_turns", "total_cost_usd", "duration_ms", "is_error", "outcome", "usage"):
        if rng.random() < 0.7:
            obj[key] = pick(rng, ODD)
    if rng.random() < 0.6:
        obj["usage"] = {k: pick(rng, [None, 0, 5, 100]) for k in new._TOKEN_KEYS if rng.random() < 0.7}
    for key in ("num_turns", "total_cost_usd", "duration_ms"):
        if key in obj and rng.random() < 0.8:
            obj[key] = pick(rng, [0, 1, 7, 2.5, 1000])
    return obj


def agents_obj(rng):
    agents = {}
    for name in ("a", "b", "c")[:rng.randrange(0, 4)]:
        rec = {}
        for m in new.METRICS + ["outcome", "extra"]:
            if rng.random() < 0.6:
                rec[m] = pick(rng, [0, 1, 2, 3.5, 100, "ok", "error", "no-exchange", None, True])
        agents[name] = rec
    return {"agents": agents}


def stdout_text(rng):
    kind = rng.randrange(8)
    if kind == 0:
        return ""
    if kind == 1:
        return "\n  \n"
    if kind == 2:
        return "not json\n"
    if kind == 3:
        return "[1, 2]\n"
    obj = claude_obj(rng) if kind < 6 else agents_obj(rng)
    return "noise\n" + json.dumps(obj) + "\n\n"


def outcome(fn, *a):
    try:
        return ("ok", fn(*a))
    except Exception as e:  # the type and message are part of the contract
        return ("err", type(e).__name__, str(e))


def printed(fn, *a):
    sink = io.StringIO()
    with contextlib.redirect_stdout(sink):
        fn(*a)
    return sink.getvalue()


class Oracle(unittest.TestCase):
    def test_parse_result_matches(self):
        for seed in SEEDS:
            text = stdout_text(random.Random(seed))
            self.assertEqual(outcome(new.parse_result, text), outcome(old.parse_result, text), seed)

    def test_report_and_printed_report_match(self):
        for seed in SEEDS:
            rng = random.Random(seed)
            results = []
            for _ in range(rng.randrange(1, 6)):
                parsed = outcome(old.parse_result, stdout_text(rng))
                results.append(parsed[1] if parsed[0] == "ok" else {"scenario": {"outcome": "unparseable"}})
            self.assertEqual(new.report(len(results), results), old.report(len(results), results), seed)
            rep = old.report(len(results), results)
            self.assertEqual(printed(new.print_report, rep), printed(old.print_report, rep), seed)
            for res in results:
                self.assertEqual(new._result_cost(res), old._result_cost(res), seed)

    def test_stats_and_fmt_match(self):
        for seed in SEEDS:
            rng = random.Random(seed)
            values = [float(pick(rng, [0, 1, 2, 3.5, 100, 1e6])) for _ in range(rng.randrange(1, 7))]
            self.assertEqual(new.stats(values), old.stats(values))
            self.assertEqual(new.fmt(values[0]), old.fmt(values[0]))

    def run_main(self, mod, argv):
        sys.argv = ["repeat.py"] + argv
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            try:
                code = mod.main()
            except SystemExit as e:
                code = ("exit", e.code)
        return code, out.getvalue(), err.getvalue()

    def test_main_end_to_end_matches(self):
        tmp = tempfile.mkdtemp(prefix="repeat-oracle-")
        self.addCleanup(lambda: shutil.rmtree(tmp, ignore_errors=True))
        count = os.path.join(tmp, "count")
        script = os.path.join(tmp, "fake.sh")
        with open(script, "w") as f:
            f.write('#!/bin/sh\nn=$(( $(cat "$COUNT" 2>/dev/null || echo 0) + 1 )); echo $n > "$COUNT"\n'
                    'case "$MODE" in\n'
                    ' multi) if [ $n = 2 ]; then s=error; else s=ok; fi; '
                    'echo "{\\"agents\\":{\\"a\\":{\\"turns\\":$n,\\"cost_usd\\":0.2,\\"outcome\\":\\"$s\\"}}}";;\n'
                    ' half) echo "{\\"num_turns\\":1,\\"total_cost_usd\\":0.5}";;\n'
                    ' nocost) echo "{\\"num_turns\\":1}";;\n'
                    ' crash) exit 7;;\n'
                    ' junk) echo nope;;\n'
                    ' *) echo "{\\"num_turns\\":$n,\\"total_cost_usd\\":0.$n,\\"duration_ms\\":${n}000}";;\n'
                    'esac\n')
        os.chmod(script, 0o755)
        os.environ["COUNT"] = count
        self.addCleanup(lambda: os.environ.pop("COUNT", None))
        self.addCleanup(lambda: os.environ.pop("MODE", None))
        cases = [("half", ["--runs", "5", "--max-cost", "1.0"]), ("half", ["--runs", "2", "--max-cost", "1.0"]),
("claude", ["--runs", "3"]), ("claude", ["--runs", "1"]), ("multi", ["--runs", "3"]),
                 ("claude", ["--runs", "6", "--max-cost", "0.35"]), ("claude", ["--runs", "2", "--max-cost", "5"]),
                 ("nocost", ["--runs", "2", "--max-cost", "1"]), ("nocost", ["--runs", "2"]), ("crash", ["--runs", "2"]),
                 ("junk", ["--runs", "2"]), ("claude", ["--runs", "0"]), ("claude", ["--runs", "2", "--timeout", "30"])]
        for mode, argv in cases:
            os.environ["MODE"] = mode
            res = []
            for tag, mod in (("new", new), ("old", old)):
                if os.path.exists(count):
                    os.remove(count)
                jpath = os.path.join(tmp, tag + ".json")
                code, out, err = self.run_main(mod, argv + ["--json", jpath, "--", script])
                saved = None
                if os.path.exists(jpath):
                    with open(jpath) as f:
                        saved = f.read()
                res.append((code, out, err.replace(tag + ".json", "J"), saved))
            self.assertEqual(res[0], res[1], (mode, argv))
        self.assertEqual(self.run_main(new, ["--runs", "2"])[0][0:1], ("exit",))


if __name__ == "__main__":
    unittest.main()
