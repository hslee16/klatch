"""roles.py against a frozen copy of itself from before the #1441 round 5 health refactor (tests/roles_frozen.py): `resolve` on
seeded command lines and scenario files (every override, default and refusal), and `run_on_pty` on small real shell scripts
(prompts answered or not, exit codes, a terminal that closes, a timeout), must give identical results. Nothing here starts a
klatch, an agent or a network connection: the children are `/bin/sh` one-liners on a pseudo-terminal."""
import os
import random
import types
import unittest
from unittest import mock

import helpers  # noqa: F401  (puts the bench directory on the import path)
import roles as new
import roles_frozen as old


def pick(rng, options):
    return options[rng.randrange(len(options))]


def args(rng):
    return types.SimpleNamespace(
        roles=pick(rng, (None, "", "integrator", "supervisor", "integrator,supervisor", "supervisor,,integrator", "boss",
                         "integrator,boss")),
        role_usd=pick(rng, (None, None, 0.5, 3)), roles_grace_s=pick(rng, (None, None, 7, 0.5)),
        roles_model=pick(rng, (None, "", "m-roles")), max_run_usd=pick(rng, (1.0, 6, 10.5)), model="m-base")


def scenario(rng):
    cfg = {}
    for key, options in (("arms", (None, ["K3"], ["B1-roles"], ["K3", "B1-roles"], [])),
                         ("members", (None, [], ["integrator"], ["supervisor", "integrator"], ["ghost"])),
                         ("model", (None, "", "m-scn")), ("per_role_usd", (None, 0.25, 2)), ("grace_s", (None, 30, 0)),
                         ("max_restarts", (None, 0, 3)), ("clearance", (None, {}, {"integrator": "public"}))):
        value = pick(rng, options)
        if value is not None:
            cfg[key] = value
    return pick(rng, (None, {}, {"roles": None}, {"roles": cfg}, {"roles": cfg}, {"roles": cfg}))


def outcome(fn, *a):
    try:
        return ("ok", fn(*a))
    except Exception as e:  # the refusal text is part of the behaviour
        return (type(e).__name__, str(e))


class ResolveTests(unittest.TestCase):
    def test_resolve_matches_on_seeded_settings(self):
        seen = set()
        for seed in range(3000):
            rng = random.Random(seed)
            a, scn = args(rng), scenario(rng)
            arm, n = pick(rng, ("K3", "B1-roles", "K3", "B1-roles", "K2", "B0")), pick(rng, (1, 2, 4))
            got, want = outcome(new.resolve, a, scn, arm, n), outcome(old.resolve, a, scn, arm, n)
            self.assertEqual(got, want, (seed, vars(a), scn, arm, n))
            seen.add(got[0] if got[1] is None else (got[0], type(got[1]).__name__))
        # no roles, a refusal and a full settings dict were all reached
        self.assertIn("ok", seen)
        self.assertIn(("ValueError", "str"), seen)
        self.assertIn(("ok", "dict"), seen)

    def test_resolve_reads_only_what_is_there(self):
        bare = types.SimpleNamespace(max_run_usd=6.0, model="m")  # no roles attributes at all
        for scn in (None, {}, {"roles": {"members": ["supervisor"], "per_role_usd": 1}}):
            self.assertEqual(outcome(new.resolve, bare, scn, "K3", 3), outcome(old.resolve, bare, scn, "K3", 3))


SCRIPTS = (
    ("answered", ["/bin/sh", "-c", 'printf "name: "; read a; printf "again> "; read b; echo "got $a $b"'], ["x", "y"]),
    ("one answer too few", ["/bin/sh", "-c", 'printf "name: "; read a; printf "more: "; sleep 1; echo "got $a"'], ["x"]),
    ("no prompt", ["/bin/sh", "-c", "echo plain; exit 3"], ["unused"]),
    ("prompt then silence closes", ["/bin/sh", "-c", 'printf "pass: "; read a; echo "[$a]"; exit 4'], ["secret"]),
    ("exit at once", ["/bin/sh", "-c", "exit 0"], []),
    ("carriage returns", ["/bin/sh", "-c", 'printf "a\\r\\nb: "; read x; printf "c\\r\\n"; echo "$x"'], ["q"]),
    ("undecodable bytes", ["/bin/sh", "-c", 'printf "\\377\\376 ok: "; read x; echo "$x"'], ["z"]),
    ("no such program", ["/nonexistent/program"], []),
)


class RunOnPtyTests(unittest.TestCase):
    def test_run_on_pty_matches_on_small_scripts(self):
        env = {"PATH": "/usr/bin:/bin", "LC_ALL": "C"}
        for name, argv, typed in SCRIPTS:
            got = new.run_on_pty(argv, list(typed), env, "/", timeout=5)
            want = old.run_on_pty(argv, list(typed), env, "/", timeout=5)
            self.assertEqual(got, want, name)

    def test_a_script_that_never_ends_is_cut_at_the_timeout_the_same_way(self):
        argv = ["/bin/sh", "-c", 'printf "wait: "; sleep 30']
        env = {"PATH": "/usr/bin:/bin"}
        got = new.run_on_pty(argv, ["a"], env, "/", timeout=1)
        want = old.run_on_pty(argv, ["a"], env, "/", timeout=1)
        self.assertEqual(got[1], want[1])
        self.assertEqual(got[0] == 0, want[0] == 0)

    def test_a_child_that_is_already_reaped_gives_exit_one_and_the_text(self):
        argv = ["/bin/sh", "-c", "echo hi"]
        for mod in (new, old):
            with mock.patch.object(mod.os, "waitpid", side_effect=ChildProcessError):
                code, text = mod.run_on_pty(argv, [], {"PATH": "/bin"}, "/", timeout=5)
            self.assertEqual((code, "hi" in text), (1, True), mod.__name__)

    def test_the_terminal_text_of_a_prompt_pins_the_typed_line_semantics(self):
        code, text = new.run_on_pty(["/bin/sh", "-c", 'printf "k: "; read a; echo "<$a>"'], ["v"], {"PATH": "/bin"}, "/", 5)
        self.assertEqual((code, "<v>" in text), (0, True))
        self.assertFalse(os.path.exists("/nonexistent"))


if __name__ == "__main__":
    unittest.main()
