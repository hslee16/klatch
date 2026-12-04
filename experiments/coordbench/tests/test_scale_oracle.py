"""scale.py against a frozen copy of itself from before the #1441 health refactor (tests/scale_frozen.py): the same inputs, seeded
and varied (missing fields, zeros, bools, roles, a store export, several sizes and arms, invalid runs), must give identical
output from stream_parts, derive, scaling and render. No process, no network, no model."""
import random
import types
import unittest

import helpers  # noqa: F401  (puts the bench directory on the import path)
import scale
import scale_frozen as old

SEEDS = range(300)


def pick(rng, options):
    return options[rng.randrange(len(options))]


def number(rng):
    return pick(rng, [None, 0, 0.0, 1, 2, 7, 16, 3.5, 120.25, 1000, 123456, 5e9, True])


def record(rng, sizes=(8, 16, 4)):
    n = pick(rng, [0, None] + list(sizes))
    rec = {"arm": pick(rng, ["B1", "K2", "K3"]), "valid": pick(rng, [True, True, True, False]),
           "scenario": pick(rng, ["s7-n8", "s7-n16", "s7-n4", "trivial", "", "a-b-n3"]),
           "wall_s": pick(rng, [None, 0, 60.0, 200.0])}
    if rng.random() < 0.9:
        sc = {"agents": n, "read_context_chars": number(rng), "hook_context_chars": number(rng),
              "inbound_context_chars": number(rng), "schema_context_chars": number(rng),
              "max_coord_result_chars": number(rng), "hook_bytes_injected": number(rng)}
        for k in list(sc):
            if rng.random() < 0.15:
                del sc[k]
        rec["scenario_metrics"] = {"scale": pick(rng, [sc, sc, sc, None, "bad", {}])}
        if rng.random() < 0.4:
            rec["scenario_metrics"]["store"] = {"hook_bytes_injected": number(rng)}
        rec["scenario_metrics"]["tickets_completed"] = number(rng)
    if rng.random() < 0.9:
        rec["metrics"] = {k: number(rng) for k in ("messages", "coordination_context_tokens", "units_completed", "git_conflicts",
                                                   "overwrites", "duplicate_work")}
    if rng.random() < 0.8:
        rec["turns"] = {"total": number(rng)}
    if rng.random() < 0.8:
        rec["spend"] = {"usd": number(rng)}
    if rng.random() < 0.5:
        rec["roles"] = {"members": pick(rng, [None, {}, {"a": 1}, {"a": 1, "b": 2}]),
                        "replacements": pick(rng, [None, {}, {"r": 1}])}
    return rec


def records(rng):
    out = []
    for _ in range(rng.randrange(0, 14)):
        r = record(rng)
        if rng.random() < 0.7:
            n = pick(rng, [8, 16, 4])
            r["scenario_metrics"] = {"scale": {"agents": n, "read_context_chars": rng.randrange(0, 5000) * 4,
                                               "hook_context_chars": rng.randrange(0, 900),
                                               "max_coord_result_chars": rng.randrange(0, 90000),
                                               "hook_bytes_injected": pick(rng, [None, 4000, 8000])},
                                     "tickets_completed": rng.randrange(0, 20)}
            r["scenario"] = "s7-n%d" % n
            r["metrics"] = {"messages": rng.randrange(0, 90), "units_completed": rng.randrange(0, 40),
                            "coordination_context_tokens": rng.randrange(0, 9000), "git_conflicts": rng.randrange(0, 5),
                            "overwrites": 0, "duplicate_work": None}
            r["spend"] = {"usd": pick(rng, [None, 0, 1.5, 4.0, 16.0])}
            r["turns"] = {"total": rng.randrange(0, 400)}
        out.append(r)
    return out


class State:
    def __init__(self, rng):
        self.read_chars = rng.randrange(0, 5000)
        self.hook_chars = rng.randrange(0, 5000)
        self.max_coord_result = rng.randrange(0, 5000)
        self.parts = {"inbound": rng.randrange(0, 300), "schema": rng.randrange(0, 300)}


class TestAgainstFrozenCopy(unittest.TestCase):
    def test_constants_are_unchanged(self):
        for name in ("METRICS", "STILL_HELPS", "STOPPED", "NOT_COMPUTED"):
            self.assertEqual(getattr(scale, name), getattr(old, name), name)
        self.assertEqual(scale.SIZE_SCENARIO.pattern, old.SIZE_SCENARIO.pattern)

    def test_stream_parts(self):
        for seed in SEEDS:
            rng = random.Random(seed)
            states = {"a%d" % i: State(rng) for i in range(rng.randrange(0, 5))}
            n = pick(rng, [0, None, 1, 3, 8])
            messages = pick(rng, [None, 0, 12, 7.5])
            self.assertEqual(scale.stream_parts(states, n, messages), old.stream_parts(states, n, messages), seed)
            self.assertEqual(scale.stream_parts(states, n), old.stream_parts(states, n), seed)

    def test_derive(self):
        for seed in SEEDS:
            rec = record(random.Random(seed))
            try:
                want = old.derive(rec)
            except Exception as e:
                with self.assertRaises(type(e)):
                    scale.derive(rec)
                continue
            self.assertEqual(scale.derive(rec), want, seed)

    def test_scaling_and_render(self):
        for seed in SEEDS:
            rs = records(random.Random(seed))
            try:
                want = old.scaling(rs)
            except Exception as e:
                with self.assertRaises(type(e)):
                    scale.scaling(rs)
                continue
            got = scale.scaling(rs)
            self.assertEqual(got, want, seed)
            self.assertEqual(scale.render(got), old.render(want), seed)

    def test_number_format_edges(self):
        for x in (None, 0, 0.0, 3, 3.0, 2.5, 999.9995, 1000.0, 1234.5, -4.0, 1e9, -1e9, 999999999.0, 1e9 + 0.5, 5e9, 0.0004):
            self.assertEqual(scale._f(x), old._f(x), x)
        self.assertEqual(scale._f(1e9), "1e+09")

    def test_a_ratio_of_exactly_one_still_helps(self):
        def rec(n, units, usd):
            return {"arm": "B1", "scenario": "s7-n%d" % n, "scenario_metrics": {"scale": {"agents": n}},
                    "metrics": {"units_completed": units}, "spend": {"usd": usd}}
        for units16, want in ((8, old.STILL_HELPS), (7, old.STOPPED), (9, old.STILL_HELPS)):
            rs = [rec(8, 4, 2.0), rec(16, units16, 4.0)]
            got = scale.scaling(rs)
            self.assertEqual(got, old.scaling(rs))
            self.assertEqual(got["arms"]["B1"]["units_per_usd"]["verdict"], want)

    def test_render_of_hand_built_tables(self):
        self.assertEqual(scale.render(None), [])
        self.assertEqual(scale.render({}), [])
        one = {"sizes": [8], "arms": {"B1": {"rows": [{"metric": "turns", "label": "t", "values": {"8": 3.0}, "n": {"8": 2},
                                                       "ratio": None}]}}}
        self.assertEqual(scale.render(one), old.render(one))
        for ratio in (None, 0.5, 1.0, 2.5, 123456.0):
            verdict = {None: old.NOT_COMPUTED, 0.5: old.STOPPED}.get(ratio, old.STILL_HELPS)
            two = {"sizes": [8, 16], "arms": {"K2": {"rows": [{"metric": "units_per_usd", "label": "u",
                                                               "values": {"8": 1.0, "16": 2.0}, "n": {"8": 1, "16": 1},
                                                               "ratio": ratio}],
                                                     "units_per_usd": {"values": {}, "ratio": ratio, "verdict": verdict}}}}
            self.assertEqual(scale.render(two), old.render(two))

    def test_oracle_is_not_vacuous(self):
        # the generators reach the interesting branches: a verdict of each kind, a roles record, a store export
        verdicts = set()
        seen_roles = seen_store = 0
        for seed in SEEDS:
            rng = random.Random(seed)
            sc = old.scaling(records(rng))
            for entry in (sc or {"arms": {}})["arms"].values():
                if "units_per_usd" in entry:
                    verdicts.add(entry["units_per_usd"]["verdict"])
            d = old.derive(record(random.Random(seed)))
            seen_roles += bool(d)
            seen_store += bool(d and d["hook_digest_bytes_per_member"] is not None)
        self.assertEqual(verdicts, {old.STILL_HELPS, old.STOPPED, old.NOT_COMPUTED})
        self.assertGreater(seen_roles, 50)
        self.assertGreater(seen_store, 10)


if __name__ == "__main__":
    unittest.main()
