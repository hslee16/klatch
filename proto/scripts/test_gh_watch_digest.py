"""Tests for the webhook digest and the receiver source checks.

Split from test_gh_watch.py by area (#1730). Run every gh-watch test with:
python3 -I proto/scripts/test_gh_watch.py (this file alone also runs). Shared fixtures and the loaded
receiver and feed modules live in gh_watch_testlib.py."""
import ast
import os
import re
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # -I leaves the script dir off sys.path
from gh_watch_testlib import RECEIVER, LAUNCHER, ghw, SHA, pr, check_run, workflow_run, push, issue  # noqa: E402


class DigestTests(unittest.TestCase):
    def d(self, event, payload, state=None):
        return ghw.digest(event, payload, state if state is not None else ghw.State())

    def test_pr_opened(self):
        (sev, text), = self.d("pull_request", pr())
        self.assertEqual(sev, "INFO")
        self.assertIn("PR #7 opened", text)
        self.assertIn("alice", text)

    def test_pr_synchronize_ready_closed_merged(self):
        (sev, text), = self.d("pull_request", pr(action="synchronize"))
        self.assertEqual((sev, "synchronize" in text or "updated" in text), ("INFO", True))
        (sev, text), = self.d("pull_request", pr(action="ready_for_review"))
        self.assertEqual(sev, "INFO")
        self.assertIn("ready for review", text)
        (sev, text), = self.d("pull_request", pr(action="closed", state="closed", merged=True))
        self.assertEqual(sev, "INFO")
        self.assertIn("merged", text)
        (sev, text), = self.d("pull_request", pr(action="closed", state="closed", merged=False))
        self.assertIn("closed", text)
        self.assertNotIn("merged", text)

    def test_a_head_outside_this_repository_is_marked_in_the_log(self):
        # #2910: a fork's branch may be named anything, revert-N included, so the log line says it is not ours
        here = {"full_name": "o/r", "id": 1}
        for head_repo, marked in (({"full_name": "m/r", "id": 2}, True), (None, True), (dict(here), False)):
            payload = pr(action="opened")
            payload["repository"] = dict(here, default_branch="main")
            payload["pull_request"]["head"]["repo"] = head_repo
            (_, text), = self.d("pull_request", payload)
            self.assertEqual(text.endswith(") from another repository"), marked, text)

    def test_pr_dirty_is_alert(self):
        out = self.d("pull_request", pr(action="synchronize", mergeable_state="dirty"))
        self.assertIn("ALERT", [s for s, _ in out])
        alert = [t for s, t in out if s == "ALERT"][0]
        self.assertIn("#7", alert)
        self.assertIn("conflict", alert)

    def test_a_closing_dirty_pr_is_no_conflict_alert(self):
        # the closed event can arrive while the payload still says open: the action alone silences the alert
        out = self.d("pull_request", pr(action="closed", state="open", mergeable_state="dirty"))
        self.assertEqual([s for s, _ in out], ["INFO"])

    def test_issue_labeled_line_names_the_label(self):
        (_, text), = self.d("issues", issue("labeled", label="needs-review"))
        self.assertEqual(text, "issue #9 labeled needs-review: A bug")

    def test_pr_mergeable_state_null_is_not_alert(self):
        out = self.d("pull_request", pr(mergeable_state=None))
        self.assertEqual([s for s, _ in out], ["INFO"])

    def test_check_run_failure_on_main_is_alert(self):
        (sev, text), = self.d("check_run", check_run("failure", "main"))
        self.assertEqual(sev, "ALERT")
        self.assertIn("main", text)
        (sev, _), = self.d("check_run", check_run("timed_out", "main"))
        self.assertEqual(sev, "ALERT")

    def test_check_run_success_is_silent(self):
        self.assertEqual(self.d("check_run", check_run("success", "main")), [])

    def test_check_run_failure_on_open_pr_is_alert_but_not_on_a_draft(self):
        st = ghw.State()
        (sev, text), = self.d("check_run", check_run("failure", "alee/x", prs=[7]), st)
        self.assertEqual(sev, "ALERT")
        self.assertIn("#7", text)
        self.d("pull_request", pr(7, "converted_to_draft", draft=True), st)
        self.assertEqual(self.d("check_run", check_run("failure", "alee/x", prs=[7]), st), [])
        self.d("pull_request", pr(7, "ready_for_review", draft=False), st)
        self.assertEqual(len(self.d("check_run", check_run("failure", "alee/x", prs=[7]), st)), 1)

    def required_state(self, *names):
        st = ghw.State()
        st.required = frozenset(names)
        return st

    def test_failed_check_not_in_the_required_list_is_info(self):
        st = self.required_state("test (ubuntu-latest)")
        (sev, text), = self.d("check_run", check_run("failure", "main", name="lint"), st)
        self.assertEqual(sev, "INFO")
        self.assertIn("lint", text)
        self.assertIn("not required", text)
        (sev, text), = self.d("check_run", check_run("failure", "alee/x", prs=[7], name="lint"), st)
        self.assertEqual(sev, "INFO")
        self.assertIn("#7", text)
        (sev, _), = self.d("workflow_run", workflow_run("failure", "main", name="Docs"), st)
        self.assertEqual(sev, "INFO")

    def test_failed_check_in_the_required_list_stays_alert(self):
        st = self.required_state("test (ubuntu-latest)")
        (sev, _), = self.d("check_run", check_run("failure", "main", name="test (ubuntu-latest)"), st)
        self.assertEqual(sev, "ALERT")
        (sev, _), = self.d("check_run", check_run("timed_out", "alee/x", prs=[7], name="test (ubuntu-latest)"), st)
        self.assertEqual(sev, "ALERT")

    def test_no_required_list_alerts_on_every_failed_check(self):
        (sev, _), = self.d("check_run", check_run("failure", "main", name="lint"), ghw.State())
        self.assertEqual(sev, "ALERT")

    def test_a_draft_stays_silent_with_a_required_list(self):
        st = self.required_state("lint")
        self.d("pull_request", pr(7, "converted_to_draft", draft=True), st)
        self.assertEqual(self.d("check_run", check_run("failure", "alee/x", prs=[7], name="lint"), st), [])

    def test_check_run_failure_on_a_branch_without_pr_is_silent(self):
        self.assertEqual(self.d("check_run", check_run("failure", "scratch")), [])

    def test_workflow_run_failure_on_main_and_on_a_branch(self):
        (sev, text), = self.d("workflow_run", workflow_run("failure", "main"))
        self.assertEqual(sev, "ALERT")
        self.assertIn("main", text)
        (sev, text), = self.d("workflow_run", workflow_run("failure", "alee/x", prs=[7]))
        self.assertEqual(sev, "ALERT")
        self.assertIn("#7", text)
        self.assertEqual(self.d("workflow_run", workflow_run("failure", "scratch")), [])
        self.assertEqual(self.d("workflow_run", workflow_run("success", "main")), [])

    def test_push_to_main(self):
        (sev, text), = self.d("push", push())
        self.assertEqual(sev, "INFO")
        self.assertIn("main moved to " + SHA[:7], text)
        self.assertIn("open PRs may now conflict", text)

    def test_push_elsewhere_or_deleted_is_silent(self):
        self.assertEqual(self.d("push", push("refs/heads/alee/x")), [])
        self.assertEqual(self.d("push", push(deleted=True)), [])

    def test_issues(self):
        (sev, text), = self.d("issues", issue())
        self.assertEqual(sev, "INFO")
        self.assertIn("issue #9 opened", text)
        (sev, text), = self.d("issues", issue("labeled", label="bug"))
        self.assertIn("labeled", text)
        self.assertIn("bug", text)
        self.assertEqual(self.d("issues", issue("closed")), [])

    def test_unknown_event_and_issue_comment_emit_nothing(self):
        self.assertEqual(self.d("star", {"action": "created"}), [])
        self.assertEqual(self.d("issue_comment", {"action": "created", "comment": {"body": "hi"}}), [])

    def test_control_characters_stripped_and_truncated(self):
        evil = "fix\x1b[31m red\r\nALERT forged\x00‮" + "x" * 500
        out = self.d("pull_request", pr(title=evil))
        for _, text in out:
            self.assertNotRegex(text, r"[\x00-\x1f\x7f‮ ]")
            self.assertLessEqual(len(text), 400)

    def test_a_failing_workflow_from_a_fork_main_is_not_main_red(self):
        # #2751: a fork PR made from the fork's own `main` carries our default branch name
        p = workflow_run("failure", "main")
        p["workflow_run"]["head_repository"] = {"full_name": "mallory/klatch"}
        self.assertEqual(self.d("workflow_run", p), [])
        p["workflow_run"]["head_repository"] = {"full_name": "hslee16/klatch"}
        (sev, text), = self.d("workflow_run", p)
        self.assertEqual(sev, "ALERT")
        self.assertIn("main is red", text)

    def test_a_failing_check_on_a_fork_pr_from_main_is_a_pr_line(self):
        p = check_run("failure", "main", prs=[7])
        p["repository"] = dict(p["repository"], id=1)
        p["check_run"]["pull_requests"][0]["head"] = {"repo": {"id": 2}}
        (sev, text), = self.d("check_run", p)
        self.assertEqual(sev, "ALERT")
        self.assertIn("on PR #7", text)
        self.assertNotIn("main is red", text)

    def test_a_passing_check_on_a_fork_pr_from_main_completes_the_green_line(self):
        state = ghw.State()
        state.required = frozenset({"test"})
        p = check_run("success", "main", prs=[7])
        p["check_run"]["check_suite"]["head_repository"] = {"full_name": "mallory/klatch"}
        (sev, text), = self.d("check_run", p, state)
        self.assertEqual((sev, text), ("INFO", "required checks green on PR #7 at %s (1 required)" % SHA[:7]))

    def test_garbage_payload_does_not_raise(self):
        self.assertEqual(self.d("pull_request", {"action": "opened"}), [])
        self.assertEqual(self.d("push", "not a dict"), [])


def _imported(node):
    """The module names an import statement names (none for any other node)."""
    if isinstance(node, ast.Import):
        return [a.name for a in node.names]
    if isinstance(node, ast.ImportFrom):
        return [node.module or ""]
    return []


LOADED_BANNED_IMPORTS = {"subprocess", "socket", "http", "urllib", "requests", "httpx", "urllib3", "aiohttp", "ftplib",
                         "smtplib", "telnetlib"}
LOADED_BANNED_WORDS = ("os.system", "os.popen", "eval(", "exec(", "shell=True", "importlib")


# A banned-string scan, not URL sanitization: the host may sit anywhere in a string (a URL, a bare host, a prose
# mention) and every position must be flagged, so an exact hostname comparison would weaken this guard.
GITHUB_API_HOST = re.compile(r"api\.github\.com")


def _looks_like_github_call(text):
    v = text.strip()
    return v == "gh" or v.startswith("gh ") or GITHUB_API_HOST.search(v) is not None


def _loaded_module_findings(src):
    """What a module the receiver loads must not hold: a process, socket or HTTP import, a gh call or GitHub API string,
    or a word that runs code. Empty when clean."""
    nodes = list(ast.walk(ast.parse(src)))
    imported = {n.split(".")[0] for node in nodes for n in _imported(node)}
    texts = [node.value for node in nodes if isinstance(node, ast.Constant) and isinstance(node.value, str)]
    return (sorted(imported & LOADED_BANNED_IMPORTS) + [v for v in texts if _looks_like_github_call(v)]
            + [w for w in LOADED_BANNED_WORDS if w in src])


class LooksLikeGithubCallTests(unittest.TestCase):
    def test_flags_the_host_at_any_position(self):
        for v in ("https://api.github.com/repos", "https://evil.example/api.github.com",
                  "https://api.github.com.evil.example", "api.github.com", "gh pr list", "gh"):
            self.assertTrue(_looks_like_github_call(v), v)

    def test_ignores_other_strings(self):
        for v in ("https://example.com", "ghost", "apixgithubxcom"):
            self.assertFalse(_looks_like_github_call(v), v)


class SourceTests(unittest.TestCase):
    """The watcher is read-only: no gh call, no GitHub API, no HTTP client (#1329)."""

    def test_no_gh_invocation_or_http_client(self):
        with open(RECEIVER, encoding="utf-8") as f:
            src = f.read()
        tree = ast.parse(src)
        for node in ast.walk(tree):
            if isinstance(node, ast.Import):
                names = [a.name for a in node.names]
            elif isinstance(node, ast.ImportFrom):
                names = [node.module or ""]
            else:
                names = []
            for n in names:
                for bad in ("urllib.request", "http.client", "requests", "httpx", "urllib3", "aiohttp", "ftplib",
                            "smtplib", "telnetlib"):
                    self.assertFalse(n == bad or n.startswith(bad + "."), "imports " + n)
            if isinstance(node, ast.Constant) and isinstance(node.value, str):
                v = node.value.strip()
                self.assertFalse(v == "gh" or v.startswith("gh "), "string looks like a gh call: " + v)
                self.assertNotIn("api.github.com", v)
        calls = [n for n in ast.walk(tree) if isinstance(n, ast.Call) and isinstance(n.func, ast.Attribute)
                 and isinstance(n.func.value, ast.Name) and n.func.value.id == "subprocess"]
        self.assertEqual([c.func.attr for c in calls], ["run"], "the only subprocess use is the one klatch post")
        for word in ("os.system", "os.popen", "eval(", "exec(", "shell=True"):
            self.assertNotIn(word, src.replace("never " + word, ""))

    def test_loaded_modules_run_nothing_and_open_nothing(self):
        """The digest and claim modules the receiver loads (split out of it) import no process, socket or HTTP module
        and hold no gh call: the receiver's one klatch post stays the only program run."""
        for name in ("gh-watch-digest.py", "gh-watch-claim.py"):
            with open(os.path.join(os.path.dirname(RECEIVER), name), encoding="utf-8") as f:
                src = f.read()
            self.assertEqual(_loaded_module_findings(src), [], name)

    def test_launcher_forward_command_prints_and_runs_nothing(self):
        with tempfile.TemporaryDirectory() as t:
            rec = os.path.join(t, "ran")
            fake = os.path.join(t, "bin")
            os.mkdir(fake)
            with open(os.path.join(fake, "gh"), "w") as f:
                f.write('#!/bin/sh\necho "$@" >> "%s"\nexit 0\n' % rec)
            os.chmod(os.path.join(fake, "gh"), 0o755)
            env = {"PATH": fake + ":/usr/bin:/bin", "HOME": t, "TMPDIR": t}
            r = subprocess.run([LAUNCHER, "forward-command", "--out-dir", t], env=env, capture_output=True,
                               text=True, timeout=30)
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertIn("gh auth refresh -s admin:repo_hook", r.stdout)
            self.assertIn("gh webhook forward", r.stdout)
            self.assertIn("--repo=hslee16/klatch", r.stdout)
            self.assertIn("--events=pull_request,check_run,workflow_run,push,issues,issue_comment", r.stdout)
            self.assertIn("http://127.0.0.1:", r.stdout)
            self.assertFalse(os.path.exists(rec), "forward-command ran gh")

    def test_launcher_refuses_out_dir_in_klatch_home(self):
        with tempfile.TemporaryDirectory() as t:
            env = {"PATH": "/usr/bin:/bin", "HOME": t, "TMPDIR": t}
            r = subprocess.run([LAUNCHER, "serve", "--out-dir", os.path.join(t, ".klatch", "x")], env=env,
                               capture_output=True, text=True, timeout=30)
            self.assertNotEqual(r.returncode, 0)
            self.assertIn(".klatch", r.stderr)


if __name__ == "__main__":
    unittest.main(verbosity=1)
