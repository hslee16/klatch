"""The container reaper for Orchestrator.inc runs (#1936, #1267, SPEC 14.2 and 14.3 step 6).

A fake `ao` (prints a JSON file) and a fake `klatch` (asks for the passphrase on a real terminal, as klatch does) stand in:
no model, no key, no network, no real store. The passphrase is random and lives only inside the reaper.
Run: python3 -I experiments/factory-smoke/test_reaper.py"""
import json
import os
import shutil
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "..", "coordbench"))
import reaper  # noqa: E402

FAKE_AO = """#!/bin/sh
[ -f "$FAKE_AO_FAIL" ] && { echo "daemon is not running" >&2; exit 1; }
cat "$FAKE_AO_JSON"
"""

# A klatch that behaves like the real one where it matters: the passphrase is read from the controlling terminal with echo
# off, `admin init-passphrase` stores it (asked twice), `anchor reap` asks once and refuses a wrong one.
FAKE_KLATCH = r'''#!/usr/bin/env python3
import getpass, os, sys
home = os.environ["KLATCH_HOME"]
store = os.path.join(home, "pass")
args = sys.argv[1:]
if os.environ.get("FAKE_KLATCH_REFUSE"):
    print("Error: this needs a terminal of your own", file=sys.stderr); sys.exit(1)
if args[:2] == ["admin", "init-passphrase"]:
    a = getpass.getpass("new admin passphrase: "); b = getpass.getpass("new admin passphrase again: ")
    if a != b: print("the two passphrases differ"); sys.exit(1)
    open(store, "w").write(a); sys.exit(0)
if args[:2] == ["anchor", "reap"]:
    p = getpass.getpass("admin passphrase to approve `anchor reap`: ")
    if p != open(store).read(): print("Error: wrong passphrase; nothing was done"); sys.exit(1)
    d = args[args.index("--dir") + 1]
    with open(os.path.join(home, "reaped.log"), "a") as f:
        f.write(",".join(sorted(os.listdir(d))) + "\n")
    sys.exit(0)
print("unknown", args); sys.exit(2)
'''


def session(sid, status="working", terminated=False):
    return {"id": sid, "projectId": "p", "role": "worker", "status": status, "activity": status,
            "isTerminated": terminated}


class Base(unittest.TestCase):
    def setUp(self):
        self.root = os.path.realpath(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.root, True)
        j = lambda *p: os.path.join(self.root, *p)
        self.home, self.keys, self.done, self.log = j("klatch-home"), j("keys"), j("done"), j("reaper.log")
        for d in (self.home, self.keys):
            os.makedirs(d)
        self.ao, self.klatch = j("ao"), j("klatch")
        self.ao_json = j("ao.json")
        for path, text in ((self.ao, FAKE_AO), (self.klatch, FAKE_KLATCH)):
            with open(path, "w") as f:
                f.write(text)
            os.chmod(path, 0o755)
        self.env = {"PATH": "/usr/bin:/bin", "KLATCH_HOME": self.home, "KLATCH_KEY_DIR": self.keys,
                    "FAKE_AO_JSON": self.ao_json, "FAKE_AO_FAIL": j("ao-fails")}
        self.now = 1000.0
        self.set_sessions()

    def set_sessions(self, *sessions):
        with open(self.ao_json, "w") as f:
            json.dump({"data": list(sessions), "meta": {}}, f)

    def make(self, **kw):
        args = dict(root=self.root, ao=self.ao, klatch=self.klatch, env=self.env, done_dir=self.done, log=self.log,
                    grace_s=120)
        args.update(kw)
        return reaper.Reaper(**args)

    def reaped(self):
        p = os.path.join(self.home, "reaped.log")
        return open(p).read().splitlines() if os.path.exists(p) else []

    def log_lines(self):
        return [json.loads(l) for l in open(self.log).read().splitlines()] if os.path.exists(self.log) else []


class Names(unittest.TestCase):
    def test_anchor_file_names_follow_klatchs_rule(self):
        self.assertEqual(reaper.anchor_file_name("ao:fixture-1"), "ao_3afixture-1")
        self.assertEqual(reaper.anchor_file_name("mission/42"), "mission_2f42")
        self.assertEqual(reaper.anchor_file_name("plain.name-1"), "plain.name-1")

    def test_the_item_of_a_session_is_ao_colon_id(self):
        self.assertEqual(reaper.item_of({"id": "fixture-1"}), "ao:fixture-1")


class Finished(unittest.TestCase):
    def test_a_terminated_session_is_finished_at_once(self):
        st = reaper.Tracker(grace_s=120)
        self.assertEqual(st.finished([session("a", "idle", terminated=True), session("b", "working")], now=0), ["ao:a"])

    def test_exited_counts_only_after_the_grace_and_only_if_it_stays_exited(self):
        st = reaper.Tracker(grace_s=120)
        self.assertEqual(st.finished([session("a", "exited")], now=0), [])
        self.assertEqual(st.finished([session("a", "exited")], now=119), [])
        self.assertEqual(st.finished([session("a", "exited")], now=121), ["ao:a"])

    def test_a_session_that_comes_back_resets_its_clock(self):
        st = reaper.Tracker(grace_s=120)
        st.finished([session("a", "exited")], now=0)
        st.finished([session("a", "working")], now=100)
        self.assertEqual(st.finished([session("a", "exited")], now=200), [])
        self.assertEqual(st.finished([session("a", "exited")], now=330), ["ao:a"])

    def test_an_item_is_reported_once(self):
        st = reaper.Tracker(grace_s=0)
        self.assertEqual(st.finished([session("a", "idle", terminated=True)], now=0), ["ao:a"])
        self.assertEqual(st.finished([session("a", "idle", terminated=True)], now=5), [])

    def test_orchestrator_sessions_are_not_workers(self):
        st = reaper.Tracker(grace_s=0)
        s = dict(session("o", "exited", terminated=True), role="orchestrator")
        self.assertEqual(st.finished([s], now=0), [])


class Polling(Base):
    def test_a_finished_session_gets_a_marker_and_one_reap_on_a_real_terminal(self):
        r = self.make()
        self.set_sessions(session("fixture-1", "idle", terminated=True), session("fixture-2", "working"))
        out = r.poll_once(now=self.now)
        self.assertEqual(out["finished"], ["ao:fixture-1"])
        self.assertEqual(os.listdir(self.done), ["ao_3afixture-1"])
        self.assertEqual(self.reaped(), ["ao_3afixture-1"], "the fake klatch only accepts the passphrase from a terminal")
        again = r.poll_once(now=self.now + 10)
        self.assertEqual(again["finished"], [])
        self.assertEqual(self.reaped(), ["ao_3afixture-1"], "no new item, no second reap")

    def test_the_summary_line_has_time_workers_live_and_finished(self):
        r = self.make()
        self.set_sessions(session("a", "working"), session("b", "idle", terminated=True),
                          dict(session("o", "working"), role="orchestrator"))
        r.poll_once(now=self.now)
        line = self.log_lines()[-1]
        self.assertEqual((line["workers"], line["live"], line["finished"]), (2, 1, ["ao:b"]))
        self.assertEqual(line["t"], self.now)

    def test_the_passphrase_is_never_written_where_a_log_can_hold_it(self):
        r = self.make()
        self.set_sessions(session("a", "idle", terminated=True))
        r.poll_once(now=self.now)
        secret = r.seam._passphrase
        logged = open(self.log).read() + "".join(open(os.path.join(self.done, f)).read() for f in os.listdir(self.done))
        self.assertNotIn(secret, logged)

    def test_a_failing_ao_is_logged_and_the_next_poll_works(self):
        r = self.make()
        open(self.env["FAKE_AO_FAIL"], "w").close()
        out = r.poll_once(now=self.now)
        self.assertIn("ao", out["error"])
        os.remove(self.env["FAKE_AO_FAIL"])
        self.set_sessions(session("a", "idle", terminated=True))
        self.assertEqual(r.poll_once(now=self.now + 5)["finished"], ["ao:a"])

    def test_a_reap_that_fails_is_retried_on_the_next_poll(self):
        r = self.make()
        self.set_sessions(session("a", "idle", terminated=True))
        r.poll_once(now=self.now)  # sets the passphrase and reaps
        os.remove(os.path.join(self.home, "reaped.log"))
        good = r.seam._passphrase
        r.seam._passphrase = "not the stored one"  # a wrong passphrase makes the fake refuse
        self.set_sessions(session("a", "idle", terminated=True), session("b", "idle", terminated=True))
        out = r.poll_once(now=self.now + 5)
        self.assertIn("reap failed", out.get("error", ""))
        self.assertEqual(self.reaped(), [])
        r.seam._passphrase = good
        out = r.poll_once(now=self.now + 10)
        self.assertNotIn("error", out)
        self.assertEqual(self.reaped(), ["ao_3aa,ao_3ab"], "the marker stayed, so the item is reaped once the path works")


class DroppedWhenThePathCannotBeBuilt(Base):
    def test_a_klatch_that_refuses_the_terminal_drops_the_reaper_and_keeps_logging(self):
        self.env["FAKE_KLATCH_REFUSE"] = "1"
        r = self.make()
        self.set_sessions(session("a", "idle", terminated=True), session("b", "working"))
        out = r.poll_once(now=self.now)
        self.assertTrue(r.dropped)
        self.assertIn("dropped", json.dumps(self.log_lines()))
        self.assertEqual(self.reaped(), [])
        later = r.poll_once(now=self.now + 5)
        self.assertEqual(later["workers"], 2, "worker counts keep flowing for the driver")
        self.assertEqual(self.reaped(), [])
        self.assertIn("claims wait for their lease", json.dumps(self.log_lines()))


class StoreGuard(Base):
    def test_a_store_outside_the_run_root_is_refused_before_anything_runs(self):
        outside = os.path.realpath(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, outside, True)
        self.env["KLATCH_HOME"] = outside
        with self.assertRaises(reaper.Refused):
            self.make()
        self.assertFalse(os.path.exists(self.done))

    def test_a_key_directory_outside_the_run_root_is_refused(self):
        outside = os.path.realpath(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, outside, True)
        self.env["KLATCH_KEY_DIR"] = outside
        with self.assertRaises(reaper.Refused):
            self.make()

    def test_a_symlink_out_of_the_root_is_followed_and_refused(self):
        outside = os.path.realpath(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, outside, True)
        link = os.path.join(self.root, "link")
        os.symlink(outside, link)
        self.env["KLATCH_HOME"] = link
        with self.assertRaises(reaper.Refused):
            self.make()

    def test_the_users_own_klatch_home_is_never_accepted(self):
        self.env["KLATCH_HOME"] = os.path.expanduser("~/.klatch")
        with self.assertRaises(reaper.Refused):
            self.make(root=os.path.expanduser("~"))

    def test_a_private_home_may_use_its_own_klatch_dir_only_when_said_so(self):
        # inside the run's container HOME is the run's own, so ~/.klatch is the run's store; outside it never is
        fake_home = os.path.join(self.root, "home")
        os.makedirs(os.path.join(fake_home, ".klatch"))
        old = os.environ.get("HOME")
        os.environ["HOME"] = fake_home
        self.addCleanup(lambda: os.environ.__setitem__("HOME", old) if old else os.environ.pop("HOME", None))
        self.env["KLATCH_HOME"] = os.path.join(fake_home, ".klatch")
        self.env["KLATCH_KEY_DIR"] = os.path.join(fake_home, ".klatch", "keys")
        os.makedirs(self.env["KLATCH_KEY_DIR"])
        with self.assertRaises(reaper.Refused):
            self.make()
        self.make(private_home=True)

    def test_no_klatch_home_at_all_is_refused(self):
        del self.env["KLATCH_HOME"]
        with self.assertRaises(reaper.Refused):
            self.make()

    def test_an_identity_file_in_the_environment_is_refused(self):
        self.env["KLATCH_IDENTITY_FILE"] = os.path.join(self.root, "x.bundle")
        with self.assertRaises(reaper.Refused):
            self.make()


class Main(Base):
    def test_once_prints_one_summary_and_exits_zero(self):
        self.set_sessions(session("a", "working"))
        code = reaper.main(["--root", self.root, "--ao", self.ao, "--klatch", self.klatch, "--done-dir", self.done,
                            "--log", self.log, "--once"], env=self.env, now=lambda: self.now)
        self.assertEqual(code, 0)
        self.assertEqual(self.log_lines()[-1]["workers"], 1)

    def test_a_refused_store_exits_two_and_writes_nothing(self):
        outside = os.path.realpath(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, outside, True)
        self.env["KLATCH_HOME"] = outside
        code = reaper.main(["--root", self.root, "--ao", self.ao, "--klatch", self.klatch, "--done-dir", self.done,
                            "--log", self.log, "--once"], env=self.env, now=lambda: self.now)
        self.assertEqual(code, 2)
        self.assertFalse(os.path.exists(self.log))


@unittest.skipUnless(os.environ.get("KLATCH_BIN"), "set KLATCH_BIN to a klatch binary to run the real-binary check")
class RealKlatch(Base):
    """The same flow with a real klatch in a throwaway store. klatch refuses to set the first admin passphrase from inside a
    coding-agent session (by design), so under one the reaper drops itself and this test skips; run it outside one, for
    example in a container (real-reaper-check.sh)."""

    def sh(self, *args, name="w1"):
        import subprocess
        env = dict(self.env, KLATCH_NAME=name, KLATCH_SCOPE="s")
        return subprocess.run([os.environ["KLATCH_BIN"], *args], env=env, capture_output=True, text=True, timeout=60)

    def test_a_finished_session_releases_only_its_own_claims(self):
        self.klatch = os.environ["KLATCH_BIN"]
        self.sh("post", "lobby", "hello")
        self.assertEqual(self.sh("claim", "lobby", "src/a.rs", "--anchor", "ao:fixture-1").returncode, 0)
        self.assertEqual(self.sh("claim", "lobby", "src/b.rs", "--anchor", "ao:fixture-2").returncode, 0)
        self.set_sessions(session("fixture-1", "idle", terminated=True), session("fixture-2", "working"))
        r = self.make(klatch=self.klatch)
        r.poll_once(now=self.now)
        if r.dropped and "coding-agent session" in json.dumps(self.log_lines()):
            self.skipTest("klatch refuses the first admin passphrase inside a coding-agent session (by design)")
        self.assertFalse(r.dropped, self.log_lines())
        held = self.sh("claims", "lobby").stdout
        self.assertNotIn("src/a.rs", held)
        self.assertIn("src/b.rs", held)


if __name__ == "__main__":
    unittest.main()
