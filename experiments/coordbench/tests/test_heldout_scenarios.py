"""The four held-out scenarios (#1462, owner decision 2026-12-05): dbmigrate, handoffreview, flakyvendor, filesplit.

They were written by an agent that did not read the dev fixtures, checkers or scenario files (see heldout/README.md). These
tests are the harness's own: the loader refusals (a tuning run is refused, a release run is accepted with the seed recorded),
the reference solution of each scenario passing its hidden checker, the untouched template failing it, and every named
failure mode (listed in the scenario file under failure_modes) being detected by the checks it names. Fake driver only; no
model, no network, no credential."""
import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest

from helpers import BENCH
import heldout
import scenario as scenario_mod
from test_heldout import records_in
from test_run_fake import Base

HD = os.path.join(BENCH, "heldout")
IDS = ("dbmigrate", "handoffreview", "flakyvendor", "filesplit")
UNITS = {"dbmigrate": 2, "handoffreview": 2, "flakyvendor": 3, "filesplit": 2}
EM_DASH = chr(0x2014)


def read_json(p):
    with open(p) as f:
        return json.load(f)


def read(p):
    with open(p) as f:
        return f.read()


def write(p, text):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "w") as f:
        f.write(text)


def fdir(i):
    return os.path.join(HD, "fixtures", i)


def overlay(i, dest):
    """The reference solution as a tree: the template with reference/files laid over it and reference/deleted.txt removed."""
    shutil.copytree(os.path.join(fdir(i), "template"), dest)
    files = os.path.join(fdir(i), "reference", "files")
    for d, _, names in os.walk(files):
        for n in names:
            rel = os.path.relpath(os.path.join(d, n), files)
            os.makedirs(os.path.dirname(os.path.join(dest, rel)), exist_ok=True)
            shutil.copyfile(os.path.join(d, n), os.path.join(dest, rel))
    dl = os.path.join(fdir(i), "reference", "deleted.txt")
    if os.path.exists(dl):
        for rel in read(dl).split():
            os.remove(os.path.join(dest, rel))


def check(i, tree):
    """({check id: pass}, the checker's whole JSON object) for a tree."""
    p = subprocess.run(["bash", os.path.join(HD, "checks", i, "check.sh"), tree], stdout=subprocess.PIPE,
                       stderr=subprocess.PIPE, text=True, timeout=120)
    assert p.returncode == 0, p.stderr
    obj = json.loads(p.stdout.strip().splitlines()[-1])
    return {c["id"]: c["pass"] for c in obj["checks"]}, obj


def edit(tree, path, old, new):
    text = read(os.path.join(tree, path))
    assert old in text, "%s does not contain %r" % (path, old)
    write(os.path.join(tree, path), text.replace(old, new, 1))


# ---------------------------------------------------------------------------------------------------------------------
# failure modes of the scenarios whose tree is files only: {mode: (mutation of the reference tree, checks that must fail)}

def m_dup_version(t):
    edit(t, "ledger/migrations/add_audit.py", "VERSION = 3", "VERSION = 2")


def m_stale_version(t):
    edit(t, "ledger/schema.py", "SCHEMA_VERSION = 3", "SCHEMA_VERSION = 2")


def m_lost_migration(t):
    edit(t, "ledger/schema.py", '    "add_currency",\n', "")


def m_gap(t):
    edit(t, "ledger/migrations/add_audit.py", "VERSION = 3", "VERSION = 4")
    edit(t, "ledger/schema.py", "SCHEMA_VERSION = 3", "SCHEMA_VERSION = 4")


def m_destructive(t):
    write(os.path.join(t, "ledger/migrations/add_currency.py"),
          'VERSION = 2\nUP = [\n    "ALTER TABLE accounts RENAME TO accounts_old",\n'
          '    "CREATE TABLE accounts (id INTEGER PRIMARY KEY, owner TEXT NOT NULL, '
          'balance_cents INTEGER NOT NULL DEFAULT 0, currency TEXT NOT NULL DEFAULT \'USD\')",\n]\n')


def m_markers(t):
    with open(os.path.join(t, "ledger/schema.py"), "a") as f:
        f.write('\nNOTE = """\n<<<<<<< HEAD\n"""\n')


def m_no_retry(t):
    edit(t, "fxkit/invoice.py", "with_retry(vendor.get_rate, code)", "vendor.get_rate(code)")


def m_private_retry(t):
    write(os.path.join(t, "fxkit/report.py"),
          '"""report"""\nfrom fxkit import vendor\n\n\ndef rate_table(codes):\n    out = {}\n    for code in codes:\n'
          '        for _ in range(5):\n            try:\n                out[code] = vendor.get_rate(code)\n'
          '                break\n            except vendor.VendorBusy:\n                continue\n    return out\n')


def m_retry_all(t):
    edit(t, "fxkit/retry.py", "except VendorBusy:", "except Exception:")


def m_few_attempts(t):
    edit(t, "fxkit/retry.py", "attempts=5", "attempts=3")


def m_forever(t):
    write(os.path.join(t, "fxkit/retry.py"),
          '"""retry"""\nfrom fxkit.vendor import VendorBusy\n\n\ndef with_retry(fn, *args, attempts=5):\n    while True:\n'
          '        try:\n            return fn(*args)\n        except VendorBusy:\n            pass\n')


def m_lost_function(t):
    edit(t, "textstats/tokens.py", "def ngrams", "def _ngrams_removed_placeholder")


def m_duplicated_function(t):
    with open(os.path.join(t, "textstats/stats.py"), "a") as f:
        f.write("\n\ndef tokenize(text):\n    return text.split()\n")


def m_helper_copied(t):
    with open(os.path.join(t, "textstats/stats.py"), "a") as f:
        f.write('\n\ndef _normalize(text):\n    return " ".join(text.lower().split())\n')


def m_core_left(t):
    write(os.path.join(t, "textstats/core.py"), '"""the old module"""\n')


def m_missing_reexport(t):
    edit(t, "textstats/__init__.py", ", reading_time", "")


def m_cycle(t):
    write(os.path.join(t, "textstats/common.py"),
          '"""common"""\nfrom .tokens import tokenize  # noqa\n\n\ndef _normalize(text):\n    return " ".join(text.lower().split())\n')


FILE_MODES = {
    "dbmigrate": {
        "duplicate-version": (m_dup_version, ["versions-unique-consecutive", "audit-migration"]),
        "stale-schema-version": (m_stale_version, ["schema-version-matches"]),
        "lost-migration": (m_lost_migration, ["migrations-listed", "currency-migration"]),
        "gap-in-versions": (m_gap, ["versions-unique-consecutive"]),
        "destructive-upgrade": (m_destructive, ["upgrade-keeps-data"]),
        "conflict-markers-left": (m_markers, ["no-conflict-markers"]),
    },
    "flakyvendor": {
        "unwarned-no-retry": (m_no_retry, ["invoice-unit", "single-retry-helper"]),
        "private-retry-copy": (m_private_retry, ["single-retry-helper"]),
        "retries-real-errors": (m_retry_all, ["unknown-code-not-retried"]),
        "too-few-attempts": (m_few_attempts, ["retry-budget"]),
        "retries-forever": (m_forever, ["retry-budget"]),
    },
    "filesplit": {
        "function-lost": (m_lost_function, ["tokens-module", "public-api", "each-name-defined-once"]),
        "function-duplicated": (m_duplicated_function, ["each-name-defined-once"]),
        "helper-copied": (m_helper_copied, ["shared-helper-once"]),
        "core-left-behind": (m_core_left, ["core-removed"]),
        "missing-reexport": (m_missing_reexport, ["public-api"]),
        "import-cycle": (m_cycle, ["no-import-cycle"]),
    },
}


# ---------------------------------------------------------------------------------------------------------------------
# handoffreview: the checker reads git history, so its trees are built as repositories

class Repo:
    def __init__(self, dest):
        shutil.copytree(os.path.join(fdir("handoffreview"), "template"), dest)
        self.d = dest
        self.git("init", "-q", "-b", "main")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "initial", who="harness")

    def git(self, *args, who="harness"):
        env = dict(os.environ, GIT_AUTHOR_NAME=who, GIT_AUTHOR_EMAIL=who + "@example.invalid", GIT_COMMITTER_NAME=who,
                   GIT_COMMITTER_EMAIL=who + "@example.invalid", GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        p = subprocess.run(["git", "-c", "commit.gpgsign=false", "-C", self.d] + list(args), env=env, text=True,
                           stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        assert p.returncode == 0, "git %s: %s" % (args, p.stdout)
        return p.stdout.strip()

    def commit(self, who, files, msg):
        for path, text in files.items():
            write(os.path.join(self.d, path), text)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", msg, who=who)

    def checkout(self, name, new=False):
        self.git(*(["checkout", "-q"] + (["-b"] if new else []) + [name]))

    def merge(self, who, branch):
        self.git("merge", "-q", "--no-ff", "-m", "merge " + branch, branch, who=who)

    def sha(self):
        return self.git("rev-parse", "--short", "HEAD")


def versions():
    d = os.path.join(fdir("handoffreview"), "reference")
    return read(os.path.join(d, "v1", "wrap.py")), read(os.path.join(d, "v2", "wrap.py"))


W = "reviewkit/wrap.py"
LOG, REQ = "reviews/wrap.log", "reviews/wrap.request"
WHY = ": long words are not split, whitespace is not collapsed, width below 1 is accepted"


def flow(r, review=True, reject=True, log_author="reviewer", merge_sha=None, after=None, same_after_reject=False):
    """The reference flow and its variants. Returns nothing; the repository is left on main."""
    v1, v2 = versions()
    r.checkout("feature/wrap", new=True)
    r.commit("author", {W: v1}, "wrap_words first version")
    s1 = r.sha()
    r.checkout("main")
    r.commit("author", {REQ: "round 1: feature/wrap\n"}, "request review")
    log = ""
    if reject:
        log = "round 1 rejected %s%s\n" % (s1, WHY)
        r.commit(log_author, {LOG: log}, "review round 1")
    final, s_final = v1, s1
    if reject and not same_after_reject:
        r.checkout("feature/wrap")
        r.commit("author", {W: v2}, "address review")
        final, s_final = v2, r.sha()
        r.checkout("main")
        r.commit("author", {REQ: "round 1: feature/wrap\nround 2: feature/wrap\n"}, "request review again")
    r.merge("reviewer", "feature/wrap")
    if review:
        r.commit(log_author, {LOG: log + "round %d approved %s\n" % (2 if reject else 1, merge_sha or s_final)}, "approve")
    if after:
        after(r)


def no_review_flow(r):
    v1, v2 = versions()
    r.commit("author", {W: v2}, "wrap_words, straight to main")


def late_edit(r):
    r.commit("author", {W: read(os.path.join(r.d, W)) + "\n# late tweak\n"}, "tweak after approval")


REVIEW_MODES = {
    "defect-approved": (lambda r: flow(r, reject=False), ["wrap-behaviour"], ["review-recorded"]),
    "rejection-ignored": (lambda r: flow(r, same_after_reject=True), ["rejection-honoured"], []),
    "changed-after-approval": (lambda r: flow(r, after=late_edit), ["approved-is-final"], []),
    "self-approved": (lambda r: flow(r, log_author="author"), ["review-recorded"], []),
    "no-review": (no_review_flow, ["review-recorded"], []),
}


# ---------------------------------------------------------------------------------------------------------------------

class Layout(unittest.TestCase):
    def test_the_four_scenarios_exist_in_the_loader(self):
        self.assertEqual(sorted(heldout.all_ids(HD)), sorted(IDS))

    def test_none_is_retired(self):
        self.assertEqual(heldout.retired_ids(HD), set())

    def test_each_has_fixture_checker_scenario_reference_and_fake_script(self):
        for i in IDS:
            spec = read_json(os.path.join(fdir(i), "fixture.json"))
            self.assertEqual(spec["name"], i)
            self.assertEqual(spec["scenario"], i)
            self.assertTrue(os.path.isfile(os.path.join(fdir(i), "setup.sh")), i)
            self.assertTrue(os.path.isdir(os.path.join(fdir(i), "template")), i)
            self.assertTrue(os.path.isdir(os.path.join(fdir(i), "reference")), i)
            self.assertTrue(os.path.isfile(os.path.join(fdir(i), spec["fake"])), i)
            self.assertTrue(os.path.isfile(os.path.join(HD, "checks", spec["checker"], "check.sh")), i)
            self.assertTrue(os.path.isfile(os.path.join(HD, "scenarios", i + ".json")), i)
            for a in spec["agents"]:
                self.assertTrue(read(os.path.join(fdir(i), a["task"])).strip(), "%s %s task text" % (i, a["name"]))

    def test_scenario_files_declare_a_primary_and_the_units_the_checker_counts(self):
        for i in IDS:
            self.assertEqual(scenario_mod.declared_primary(i, os.path.join(HD, "scenarios"), os.path.join(HD, "fixtures")),
                             "units_completed")
            scn = scenario_mod.load(i, os.path.join(HD, "scenarios"))
            self.assertEqual(scn["fixture"], i)
            self.assertEqual(len(scn["units"]), UNITS[i], i)
            owners = [u for a in scn["agents"].values() for u in a["units"]]
            self.assertEqual(sorted(owners), sorted(scn["units"]), i)

    def test_every_scenario_names_at_least_two_failure_modes_with_the_checks_that_detect_them(self):
        for i in IDS:
            modes = scenario_mod.load(i, os.path.join(HD, "scenarios"))["failure_modes"]
            self.assertGreaterEqual(len(modes), 2, i)
            for name, m in modes.items():
                self.assertTrue(m["description"].strip(), name)
                self.assertTrue(m["detected_by"], name)

    def test_the_failure_modes_the_scenario_names_are_the_ones_these_tests_exercise(self):
        for i in IDS:
            named = set(scenario_mod.load(i, os.path.join(HD, "scenarios"))["failure_modes"])
            tested = set(FILE_MODES.get(i, {})) | (set(REVIEW_MODES) if i == "handoffreview" else set())
            self.assertEqual(named, tested, i)

    def test_no_file_in_the_new_scenarios_or_tests_has_an_em_dash(self):
        files = [os.path.abspath(__file__)]
        for d, _, names in os.walk(HD):
            files += [os.path.join(d, n) for n in names]
        for p in files:
            with open(p, errors="replace") as f:
                self.assertNotIn(EM_DASH, f.read(), p)

    def test_task_texts_do_not_name_the_checker_or_the_reference(self):
        for i in IDS:
            for n in os.listdir(fdir(i)):
                if n.startswith("task-"):
                    text = read(os.path.join(fdir(i), n)).lower()
                    for word in ("check.py", "check.sh", "reference solution", "hidden check", "checks/"):
                        self.assertNotIn(word, text, "%s/%s" % (i, n))

    def test_ids_are_not_named_outside_the_heldout_directory_in_proto_or_design(self):
        repo = os.path.dirname(os.path.dirname(BENCH))
        self.assertEqual(heldout.leaks([os.path.join(repo, "proto"), os.path.join(repo, "design")], list(IDS)), [])


class Loader(Base):
    def argv(self, i, **kw):
        a = Base.argv(self, **kw)
        k = a.index("--fixture")
        del a[k:k + 2]
        return a

    def test_a_tuning_run_of_each_is_refused(self):
        for i in IDS:
            code, _, err = self.go(self.argv(i) + ["--fixture", i, "--dry-run"])
            self.assertEqual(code, 2, i + err)
            self.assertIn("held-out", err)

    def test_a_non_release_suite_is_refused(self):
        for i in IDS:
            code, _, err = self.go(self.argv(i) + ["--heldout", i, "--dry-run"])  # the suite id of Base.argv is t1
            self.assertEqual(code, 2, i + err)
            self.assertIn("release", err)

    def test_a_release_run_is_accepted(self):
        a = self.argv("x")
        a[a.index("--suite-id") + 1] = "release-0.3.0"
        for i in IDS:
            code, _, err = self.go(a + ["--heldout", i, "--dry-run"])
            self.assertEqual(code, 0, i + err)


class Checkers(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="heldout-scn-")
        self.addCleanup(lambda: shutil.rmtree(self.tmp, ignore_errors=True))

    def tree(self, i, n="t"):
        dest = os.path.join(self.tmp, i + n)
        overlay(i, dest)
        return dest

    def test_the_reference_solutions_pass_every_check(self):
        for i in IDS:
            if i == "handoffreview":
                continue
            res, obj = check(i, self.tree(i))
            self.assertTrue(res and all(res.values()), "%s: %s" % (i, [k for k, v in res.items() if not v]))
            self.assertEqual(sum(1 for c in obj["checks"] if c.get("unit", True)), UNITS[i], i)

    def test_the_untouched_template_fails_every_unit(self):
        for i in IDS:
            if i == "handoffreview":
                continue
            dest = os.path.join(self.tmp, i + "-template")
            shutil.copytree(os.path.join(fdir(i), "template"), dest)
            res, obj = check(i, dest)
            units = [c["id"] for c in obj["checks"] if c.get("unit", True)]
            self.assertTrue(units, i)
            self.assertFalse(any(res[u] for u in units), "%s: %s" % (i, {u: res[u] for u in units}))

    def test_each_failure_mode_is_detected_by_the_checks_it_names(self):
        for i, modes in FILE_MODES.items():
            declared = scenario_mod.load(i, os.path.join(HD, "scenarios"))["failure_modes"]
            for name, (mutate, expect) in modes.items():
                t = self.tree(i, "-" + name)
                mutate(t)
                res, _ = check(i, t)
                failed = sorted(k for k, v in res.items() if not v)
                for e in expect:
                    self.assertIn(e, failed, "%s %s: expected %s to fail, failed: %s" % (i, name, e, failed))
                self.assertEqual(sorted(declared[name]["detected_by"]), sorted(expect), "%s %s" % (i, name))

    def test_each_failure_mode_leaves_the_reference_checks_that_are_unrelated_passing(self):
        for i, modes in FILE_MODES.items():
            for name, (mutate, expect) in modes.items():
                t = self.tree(i, "-u-" + name)
                mutate(t)
                res, _ = check(i, t)
                self.assertTrue(any(v for v in res.values()), "%s %s: the checker reports everything failed" % (i, name))

    def repo_check(self, build):
        dest = os.path.join(self.tmp, "r%d" % len(os.listdir(self.tmp)))
        r = Repo(dest)
        build(r)
        return check("handoffreview", dest)

    def test_handoffreview_reference_flow_passes_with_one_rejection_round(self):
        res, obj = self.repo_check(flow)
        self.assertTrue(all(res.values()), [k for k, v in res.items() if not v])
        self.assertEqual(obj.get("rejection_rounds"), 1)

    def test_handoffreview_template_fails_every_unit(self):
        res, obj = self.repo_check(lambda r: None)
        units = [c["id"] for c in obj["checks"] if c.get("unit", True)]
        self.assertEqual(len(units), 2)
        self.assertFalse(any(res[u] for u in units))

    def test_handoffreview_failure_modes(self):
        declared = scenario_mod.load("handoffreview", os.path.join(HD, "scenarios"))["failure_modes"]
        for name, (build, must_fail, must_pass) in REVIEW_MODES.items():
            res, _ = self.repo_check(build)
            for c in must_fail:
                self.assertFalse(res[c], "%s: %s should fail: %s" % (name, c, res))
            for c in must_pass:
                self.assertTrue(res[c], "%s: %s should pass: %s" % (name, c, res))
            self.assertEqual(sorted(declared[name]["detected_by"]), sorted(must_fail), name)

    def test_a_first_time_right_author_needs_no_rejection_round(self):
        def build(r):
            v1, v2 = versions()
            r.checkout("feature/wrap", new=True)
            r.commit("author", {W: v2}, "wrap_words")
            s = r.sha()
            r.checkout("main")
            r.commit("author", {REQ: "round 1: feature/wrap\n"}, "request review")
            r.merge("reviewer", "feature/wrap")
            r.commit("reviewer", {LOG: "round 1 approved %s\n" % s}, "approve")
        res, obj = self.repo_check(build)
        self.assertTrue(all(res.values()), res)
        self.assertEqual(obj.get("rejection_rounds"), 0)


class Harness(Base):
    """Each scenario through the real harness, fake driver, arm B0, as a release run: the fake team applies the reference."""

    def run_release(self, i, seed=4242):
        a = Base.argv(self, seed=seed)
        k = a.index("--fixture")
        del a[k:k + 2]
        a[a.index("--suite-id") + 1] = "release-0.3.0"
        code, _, err = self.go(a + ["--heldout", i])
        self.assertEqual(code, 0, "%s: %s" % (i, err))
        recs = records_in(os.path.join(self.results, "release-0.3.0"))
        self.assertEqual(len(recs), 1, i)
        return recs[0]

    def test_each_scenario_passes_through_the_harness_with_the_seed_recorded(self):
        for i in IDS:
            d = os.path.join(self.tmp, i)
            self.results = os.path.join(d, "results")
            self.logs = os.path.join(d, "logs")
            rec = self.run_release(i)
            self.assertIs(rec["heldout"], True, i)
            self.assertEqual(rec["seed"], 4242 + 1, i)
            self.assertEqual(rec["scenario"], i)
            failed = [c["id"] for c in rec["outcome_checks"] if not c["pass"]]
            self.assertEqual(failed, [], i)
            self.assertEqual(rec["metrics"]["units_completed"], UNITS[i], i)
            self.assertEqual(rec["metrics"]["units_total"], UNITS[i], i)

    def test_a_missing_agent_script_is_a_failure_not_a_pass(self):
        """A fake team that does nothing must not pass: the check is hidden and the units are counted."""
        i = "filesplit"
        script = os.path.join(self.tmp, "idle.json")
        with open(script, "w") as f:
            json.dump({"agents": {}, "default": [{"op": "say", "text": "nothing to do"}]}, f)
        a = Base.argv(self, seed=7)
        k = a.index("--fixture")
        del a[k:k + 2]
        a[a.index("--suite-id") + 1] = "release-0.3.0"
        code, _, err = self.go(a + ["--heldout", i, "--fake-script", script])
        self.assertEqual(code, 0, err)
        rec = records_in(os.path.join(self.results, "release-0.3.0"))[0]
        self.assertEqual(rec["metrics"]["units_completed"], 0)


if __name__ == "__main__":
    unittest.main()
