"""schema.py against a frozen copy of itself from before the #1441 health refactor (tests/schema_frozen.py): the same records,
seeded and mangled (identity fields of every shape, nested objects missing or the wrong type, roles, checks, isolation,
messaging), must give the same list of problems in the same order. No process, no network, no model."""
import copy
import random
import unittest

import helpers  # noqa: F401  (puts the bench directory on the import path)
import schema as new
import schema_frozen as old
from helpers import make_record

SEEDS = range(600)
HEX = "a" * 64
ODD = [None, 0, 1, True, False, "x", "", HEX, "A" * 64, "a" * 63, [], [1], {}, {"a": HEX}, {"a": "z"}, {"a": HEX, "b": None}, 3.5, -7]


def pick(rng, options):
    return options[rng.randrange(len(options))]


def mangle(rng, rec):
    rec = copy.deepcopy(rec)
    for _ in range(rng.randrange(1, 6)):
        kind = rng.randrange(6)
        if kind == 0:
            rec[pick(rng, list(old.REQUIRED_KEYS))] = pick(rng, ODD)
        elif kind == 1:
            rec.pop(pick(rng, list(old.REQUIRED_KEYS) + ["roles", "isolation"]), None)
        elif kind == 2:
            rec[pick(rng, ["arm_text_sha256", "prompt_sha256", "isolation", "messaging_verified", "roles"])] = pick(rng, ODD)
        elif kind == 3:
            parent = pick(rng, ["fixture", "klatch"])
            sub = rec.get(parent)
            if isinstance(sub, dict):
                key = pick(rng, ["seed", "facts_sha256", "version_output", "bench_commit", "name"])
                sub[key] = pick(rng, ODD)
        elif kind == 4:
            rec["outcome"] = pick(rng, list(old.OUTCOMES) + ["nope", None, 3])
        else:
            rec["schema"] = pick(rng, [1, 2, "1", None])
    return rec


class Oracle(unittest.TestCase):
    def test_constants_are_unchanged(self):
        for name in ("SCHEMA_VERSION", "OUTCOMES", "REQUIRED_KEYS", "NESTED", "ROLE_MEMBER_KEYS", "ROLE_STATES", "MESSAGING_KEYS",
                     "ISOLATION_KEYS"):
            self.assertEqual(getattr(new, name), getattr(old, name), name)

    def test_validate_record_matches_over_mangled_records(self):
        base = make_record()
        for seed in SEEDS:
            rng = random.Random(seed)
            rec = mangle(rng, base)
            self.assertEqual(new.validate_record(rec), old.validate_record(rec), seed)
        for rec in (None, [], "s", 5, {}):
            self.assertEqual(new.validate_record(rec), old.validate_record(rec))

    def test_valid_record_and_fully_populated_identity_match(self):
        rec = make_record()
        rec["arm_text_sha256"] = HEX
        rec["prompt_sha256"] = {"agent": HEX}
        rec["fixture"].update({"seed": 7, "facts_sha256": HEX})
        rec["klatch"].update({"version_output": "klatch 1", "bench_commit": "abc"})
        self.assertEqual(new.validate_record(rec), old.validate_record(rec))
        self.assertEqual(new.validate_record(rec), [])

    def test_identity_errors_match_directly(self):
        for seed in SEEDS:
            rng = random.Random(seed)
            rec = {}
            for key in ("arm_text_sha256", "prompt_sha256"):
                if rng.random() < 0.7:
                    rec[key] = pick(rng, ODD)
            if rng.random() < 0.8:
                rec["fixture"] = pick(rng, [{}, {"seed": pick(rng, ODD), "facts_sha256": pick(rng, ODD)}, pick(rng, ODD)])
            if rng.random() < 0.8:
                rec["klatch"] = pick(rng, [{}, {"version_output": pick(rng, ODD), "bench_commit": pick(rng, ODD)}, pick(rng, ODD)])
            self.assertEqual(new._identity_errors(rec), old._identity_errors(rec), seed)

    def test_roles_units_and_checks_match(self):
        for seed in SEEDS:
            rng = random.Random(seed)
            member = {k: 1 for k in old.ROLE_MEMBER_KEYS}
            member["state"] = pick(rng, list(old.ROLE_STATES) + ["bad", None])
            if rng.random() < 0.3:
                member.pop(pick(rng, list(old.ROLE_MEMBER_KEYS)))
            roles = pick(rng, [None, {}, {"members": {"a": member, "b": pick(rng, ODD)}},
                               {"members": {"a": member}, "replacements": {"r": member}}, {"members": []}, 3])
            self.assertEqual(new.validate_roles(roles), old.validate_roles(roles), seed)
            checks = [pick(rng, [{"pass": True}, {"pass": False}, {"unit": False, "pass": True}, 3, None, {"pass": 1}])
                      for _ in range(rng.randrange(6))]
            self.assertEqual(new.count_units(checks), old.count_units(checks), seed)


if __name__ == "__main__":
    unittest.main()
