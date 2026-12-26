#!/usr/bin/env python3
"""Run one scenario against one or more arms, N times each, and keep every run (#1364, SPEC sections 4, 7, 8).

    run.py --fixture trivial --arm B0,B1,K1,K2 --runs 3 --driver fake --suite-id m0-try --klatch-bin PATH
    run.py --fixture trivial --arm B0,K2 --runs 10 --dry-run          # the plan and the cost range, nothing runs

Each run gets its own scratch directory under a temp root: an empty KLATCH_HOME and KLATCH_KEY_DIR (mode 700), a HOME of
its own, a bare `origin` made for the run and one fresh clone per agent. It never reads or writes ~/.klatch, the user's
Claude settings or the Keychain, and it refuses to start when a store path resolves under the live directories or outside
the temp root. The klatch CLI is reached only through the path given by --klatch-bin; no credential is ever passed to
it or to a fake agent. The only credential that exists is the model API key, passed by the claude driver alone, from the
harness environment, never printed and never written.

Arms are interleaved in randomised blocks (one run per arm per block, SPEC 6.5). The hidden checker runs on a clone of
the final origin after the agents exit (and every --poll-s seconds while they run, for time_to_first_pass). A per-run
spend cap and wall cap kill the team (outcomes spend-cap and timeout); a suite cap stops the suite and is recorded.
Records go to results/<suite-id>/<scenario>/<arm>/<run-id>.json, one line per run to results/LEDGER.md, stream logs to
--logs-dir outside the repository.

A cap over the whole plan (#1380): --plan-spend-file FILE --max-plan-usd N carry the spend across calls (planspend.py), a run that
could take the plan above N is not started, and a missing or corrupt spend file is refused. Calls that share a suite id keep
every call in suite.json ("calls").

Exit codes: 0 every run ok, 1 some run was not ok or not valid, 2 refused (usage, guard, missing approval), 3 suite or plan cap hit.
Real agents (--driver claude) cost money: they are refused unless --budget-approved-in names a valid budget approval file (JSON
outside the repository, see approval.py: approver, caps, models, expiry), whose numbers become the caps if lower and whose
approver, scope and path are recorded in the ledger header. This file is tested only with the fake driver.
"""
import fcntl
import json
import os
import random
import shutil
import signal
import sys
import tempfile
import threading
import time

import fixture as fixture_mod
import drivers
import draftarms
import isolation
import approval as approval_mod
import roles as roles_mod
import schema
import storeexport
# the names below were defined here before the split (#1455); tests and callers still reach them as run.NAME
from runcli import BASELINE_SUITE_ID, PILOT_SUITE_ID, DEFAULT_ARMS, DEFAULT_RUN_USD, DEFAULT_SUITE_USD, dry_run, estimate, load_cost_model, model_ratio, parse_args, resolve_caps, canary_problem  # noqa: F401
from runenv import GuardError, commit_of, git, guard_paths, inside, kill_group, klatch_facts, minimal_env, now_iso, sha256_file  # noqa: F401
from runexec import RunExecution, RunSpot
from runprompt import TASK_BOARD, build_prompt  # noqa: F401
import metricver
import planspend
import preregister
import runidentity
import heldout

HERE = os.path.dirname(os.path.abspath(__file__))


def plan_runs(arms, runs, seed):
    """Interleaved blocks: block b holds one run of each arm in an order drawn from the seed (SPEC 6.5)."""
    rng = random.Random(seed)
    plan = []
    for b in range(1, runs + 1):
        order = list(arms)
        rng.shuffle(order)
        plan += [(b, a) for a in order]
    return plan


class Suite:
    def __init__(self, args, fx, driver, plan):
        self.args, self.fx, self.driver, self.plan = args, fx, driver, plan
        self.spent = 0.0
        self.executed = 0
        self.failed = False
        self.cap_hit = None
        self.results_root = os.path.join(args.results_dir, args.suite_id)
        self.tmp_root = os.path.realpath(args.tmp_root)
        self.logs_root = args.logs_dir

    def run_one(self, arm, block, seed, run_id):
        started = now_iso()
        t_start = time.monotonic()
        scratch = tempfile.mkdtemp(prefix="cb-%s-" % run_id[-12:], dir=self.tmp_root)
        os.chmod(scratch, 0o700)
        isolation.write_owner(scratch)
        # while agents run the logs are in a directory with a random name (hidden); it takes the name logs_root/run_id afterwards
        tok = isolation.token()
        log_dir = os.path.join(self.logs_root, tok)
        os.makedirs(log_dir)
        marker = isolation.live_marker(self.logs_root, tok)
        rec = self.skeleton(run_id, arm, seed, started)
        notes, final = [], os.path.join(self.logs_root, run_id)
        if rec["supersedes"]:
            notes.append("rerun of %s: %s" % (rec["supersedes"], self.args.rerun_reason.strip()))
        published = False
        try:
            try:
                self.execute(rec, RunSpot(arm, seed, scratch, log_dir), notes)
            except (GuardError, fixture_mod.FixtureError, RuntimeError, OSError) as e:
                rec["outcome"], rec["valid"] = "error", False
                notes.append("setup failed: %s" % e)
            finally:
                isolation.restore(os.path.join(scratch, "agents"))  # hidden while agents ran (isolation.hide)
                isolation.restore(log_dir)
                shutil.rmtree(scratch, ignore_errors=True)
            rec["end"] = now_iso()
            rec["wall_s"] = round(time.monotonic() - t_start, 3) if rec["wall_s"] is None else rec["wall_s"]
            rec["notes"] = "; ".join(notes)
            rec = self.publish_logs(log_dir, final, rec, tok)
            published = True
            return rec
        finally:  # a SIGTERM or SIGINT ends the run here: the logs keep their public name, nothing random is left behind
            if not published and os.path.isdir(log_dir):
                self.publish_logs(log_dir, final, dict(rec, notes="interrupted"), tok)
            if os.path.exists(marker):
                os.unlink(marker)

    def publish_logs(self, work, final, rec, tok):
        """Rename the log directory to its public name (an older directory of the same run id is replaced) and make the
        record say so. The directory is hidden again when another process has a run in progress under this logs root: its
        agents could list this one (chmod u+rx to read it once that run is over)."""
        shutil.rmtree(final, ignore_errors=True)
        os.rename(work, final)
        rec = json.loads(json.dumps(rec).replace(json.dumps(work)[1:-1], json.dumps(final)[1:-1]))
        if isolation.other_live(self.logs_root, tok):
            isolation.hide(final)
            rec["notes"] = "; ".join(x for x in (rec["notes"], "log directory left unlistable (mode 0300): another run is live under this "
                                                 "logs root; chmod u+rx %s when it is over" % final) if x)
        return rec

    def _mode(self):
        return getattr(self.args, "spend_route", None)

    def _billing(self):
        """The record's billing object for a real driver (never the credential): a subscription run's cost is an estimate
        from API prices, not an amount billed (#1365). A fake driver run has none."""
        mode = self._mode()
        if not mode:
            return {}
        return {"billing": {"mode": mode, "cost_basis": "billed" if mode == "api" else "estimate, not billed"}}

    def skeleton(self, run_id, arm, seed, started):
        a = self.args
        sha, schema_no, version_output = self.klatch_facts
        rec = {
            "schema": schema.SCHEMA_VERSION, "run_id": run_id, "milestone": a.suite_id, "scenario": self.fx.name,
            "topology": self.fx.topology, "arm": arm, "arm_text_version": a.arm_text_version,
            "metric_version": metricver.METRIC_VERSION, "preregistration": a.prereg,
            "heldout": bool(getattr(a, "heldout_run", False)),
            **runidentity.identity(a, self.fx, arm, seed), "seed": seed, "valid": True,
            "supersedes": a.supersedes.strip() if a.supersedes else None,
            "models": {"agent": a.model or self.driver.name, "roles": a.roles_model if roles_mod.is_role_arm(arm) else None,
                       "resolved_ids": []},
            "claude_code_version": self.driver_version, "klatch": {"commit": self.commit, "binary_sha256": sha,
                                                                    "store_schema": schema_no, "version_output": version_output,
                                                                    "bench_commit": self.bench_commit},
            "temperature": "default",
            **self._billing(),
            "caps": {"per_run_usd": a.max_run_usd, "suite_usd": a.max_suite_usd, "wall_s": a.wall_s,
                     "max_turns_per_agent": a.max_turns},
            "start": started, "end": None, "wall_s": None, "time_to_first_pass_s": None, "outcome": "error",
            "spend": {"usd": 0.0, "estimated": False}, "turns": {"total": 0, "per_agent": {}},
            "tokens": {"input": 0, "output": 0, "cache_read": 0, "cache_creation": 0},
            "tool_calls": {"total": 0, "by_tool": {}},
            "metrics": {"units_total": 0, "units_completed": 0, "duplicate_work": None, "git_conflicts": None,
                        "claim_conflicts": None, "overwrites": None, "messages": None, "human_interventions": None,
                        "coordination_context_tokens": None, "idle_turns": None},
            "outcome_checks": [], "roles": None, "isolation": None, "messaging_verified": None,
            "artifacts": {"streams": None, "store_export": None, "checker_report": None}, "notes": "",
        }
        if getattr(a, "canaries", None):  # #3073: only a run that had canaries says so
            rec["canaries"] = a.canaries
        return rec

    def execute(self, rec, spot, notes):
        """One run's execution (runexec.RunExecution); git is looked up here so that run.git can be patched."""
        RunExecution(self, git, rec, spot, notes).execute()

    def write_record(self, rec):
        d = os.path.join(self.results_root, rec["scenario"], rec["arm"])
        os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, rec["run_id"] + ".json"), "w") as f:
            json.dump(rec, f, indent=2, sort_keys=True)
            f.write("\n")
        ledger = os.path.join(self.args.results_dir, "LEDGER.md")
        with open(ledger, "a") as f:
            f.write("%s | %s | %s | %s | %s | %.4f%s\n" % (rec["run_id"], rec["scenario"], rec["arm"], rec["outcome"],
                                                          str(rec["valid"]).lower(), rec["spend"]["usd"],
                                                          " | canaries ok" if rec.get("canaries") else ""))

    def write_meta(self, started, ended=None, not_run=()):
        a = self.args
        meta = {"suite_id": a.suite_id, "fixture": self.fx.name, "arms": a.arm_list, "runs_per_arm": a.runs,
                "seed": a.seed, "driver": self.driver.name, "model": a.model,
                "caps": {"per_run_usd": a.max_run_usd, "suite_usd": a.max_suite_usd, "wall_s": a.wall_s},
                "budget_approved_in": a.budget_approved_in, "budget_approval": a.approval, "preregistration": a.prereg, "planned": len(self.plan), "executed": self.executed,
                "spent_usd": round(self.spent, 6), "cap_hit": self.cap_hit, "not_run": list(not_run),
                "started": started, "ended": ended}
        if getattr(a, "heldout_run", False):
            meta["heldout"] = True  # only a held-out suite says so: the frozen oracle of dev suites is unchanged
        plan = getattr(a, "plan_ledger", None)
        if plan:
            meta["plan_cap"] = {"max_usd": plan.max_usd, "spend_file": plan.path}
        if self._mode():
            meta["billing_mode"] = self._mode()
        os.makedirs(self.results_root, exist_ok=True)
        fd = os.open(self.results_root, os.O_RDONLY)  # one writer at a time, also for calls running side by side
        try:
            fcntl.flock(fd, fcntl.LOCK_EX)
            self._write_suite_json(meta)
        finally:
            os.close(fd)

    def _write_suite_json(self, meta):
        """Write suite.json. Another call of the same suite id (M0 uses one id for seven calls) is kept, never overwritten: the
        top level is this call, the latest, and `calls` lists every call, each in its own place, once there is more than one."""
        path = os.path.join(self.results_root, "suite.json")
        calls = self._read_calls(path)
        mine = [i for i, c in enumerate(calls) if _call_key(c) == _call_key(meta)]
        if mine:
            calls[mine[0]] = dict(meta)
        elif calls:
            calls.append(dict(meta))
        if len(calls) > 1:
            meta = dict(meta, calls=calls)
        tmp = path + ".tmp"
        with open(tmp, "w") as f:
            json.dump(meta, f, indent=2, sort_keys=True)
            f.write("\n")
        os.replace(tmp, path)

    def go(self):
        a = self.args
        os.makedirs(a.results_dir, exist_ok=True)
        os.makedirs(self.logs_root, exist_ok=True)
        os.makedirs(self.tmp_root, exist_ok=True)
        isolation.sweep_stale(self.tmp_root)  # what a run that was killed left behind (mode 0300)
        isolation.sweep_logs(self.logs_root)
        old = self.install_signal_handlers()
        try:
            return self.go_hidden()
        finally:
            for sig, handler in old.items():
                signal.signal(sig, handler)

    @staticmethod
    def install_signal_handlers():
        """SIGTERM and SIGINT restore the modes of every directory this process hid and then end the suite through the
        finally blocks (agents killed, scratch removed). Only in the main thread; a SIGKILL is left to sweep_stale."""
        if threading.current_thread() is not threading.main_thread():
            return {}

        def handler(signum, _frame):
            isolation.restore_all()
            raise SystemExit(128 + signum)
        return {sig: signal.signal(sig, handler) for sig in (signal.SIGTERM, signal.SIGINT)}

    @staticmethod
    def _read_calls(path):
        """The calls an earlier run.py call left in suite.json under this suite id (GuardError when it cannot be read: never
        overwritten blind)."""
        if not os.path.exists(path):
            return []
        try:
            with open(path) as f:
                d = json.load(f)
            if not isinstance(d, dict):
                raise ValueError("not an object")
        except (OSError, ValueError) as e:
            raise GuardError("%s exists and cannot be read (%s); it is not overwritten, fix or move it" % (path, e))
        calls = d.get("calls")
        return list(calls) if isinstance(calls, list) and calls else [d]

    def go_hidden(self):
        a = self.args
        self._read_calls(os.path.join(self.results_root, "suite.json"))  # refuses (GuardError) before anything starts
        self._probe_binary()
        self.commit = a.klatch_commit  # only what the caller says: the bench repository's HEAD is not the binary's commit (#1547)
        self.bench_commit = commit_of(HERE)
        self.driver_version = self.driver.version()
        started = now_iso()
        self._write_ledger_header(started)
        self.write_meta(started)
        not_run = []
        for block, arm in self.plan:
            if self._capped(arm, block):
                not_run.append(self._label(arm, block))
                continue
            self._run_planned(arm, block)
        self.write_meta(started, now_iso(), not_run)
        print("done: %d of %d runs, %.4f USD, results in %s" % (self.executed, len(self.plan), self.spent, self.results_root))
        return 3 if self.cap_hit else (1 if self.failed else 0)

    def _probe_binary(self):
        a = self.args
        probe_home = tempfile.mkdtemp(prefix="cb-probe-", dir=self.tmp_root)
        try:
            self.klatch_facts = klatch_facts(a.klatch_bin, minimal_env(os.environ, probe_home))
        finally:
            shutil.rmtree(probe_home, ignore_errors=True)

    def _approval_text(self):
        a = self.args
        if not a.approval:
            return a.budget_approved_in or "none (fake agents only)"
        return os.path.basename(a.budget_approved_in)  # the file name only: the approval's own text stays in that file

    def _write_ledger_header(self, started):
        a = self.args
        with open(os.path.join(a.results_dir, "LEDGER.md"), "a") as f:
            plan = getattr(a, "plan_ledger", None)
            f.write("# suite %s started %s, driver %s%s, caps per run %.2f suite %.2f USD%s, budget approval: %s\n"
                    % (a.suite_id, started, self.driver.name, ", billing %s" % self._mode() if self._mode() else "", a.max_run_usd,
                       a.max_suite_usd, ", plan cap %.2f USD (spend file %s)" % (plan.max_usd, plan.path) if plan else "",
                       self._approval_text()))
            if a.prereg and a.prereg.get("status"):
                f.write("# suite %s pre-registration: none, %s\n" % (a.suite_id, a.prereg["status"]))
            elif a.prereg:
                f.write("# suite %s pre-registration: section 15 sha256 %s, signed by %s on %s\n" % (
                    a.suite_id, a.prereg["section_sha256"], a.prereg["signed_by"], a.prereg["signed_on"]))

    def _label(self, arm, block):
        return "%s-%s-r%02d" % (self.fx.name, arm, block)

    def _capped(self, arm, block):
        """True when this planned run is not run: a suite cap was hit before it, or the next run could cross the cap now."""
        a = self.args
        self._plan_capped(arm, block)
        if not self.cap_hit and self.spent + a.max_run_usd > a.max_suite_usd:
            self.cap_hit = {"reason": "suite-cap", "spent_usd": round(self.spent, 6),
                            "suite_usd": a.max_suite_usd, "before_run": self._label(arm, block)}
            print("suite spend cap: %.2f of %.2f USD spent; the next run could cost %.2f, stopping"
                  % (self.spent, a.max_suite_usd, a.max_run_usd))
        return bool(self.cap_hit)

    def _plan_capped(self, arm, block):
        """Record a plan-cap stop when the plan's total, as the spend file says now (other calls count), plus this call's per-run cap
        would exceed the cap over the plan, or the file can no longer be read."""
        plan = getattr(self.args, "plan_ledger", None)
        if not plan or self.cap_hit:
            return
        try:
            spent = plan.spent()
        except planspend.PlanSpendError as e:
            self.cap_hit = {"reason": "plan-spend-unreadable", "detail": str(e), "before_run": self._label(arm, block)}
            print("plan spend cap: %s, stopping" % e)
            return
        if spent + self.args.max_run_usd > plan.max_usd:
            self.cap_hit = {"reason": "plan-cap", "plan_spent_usd": round(spent, 6), "plan_usd": plan.max_usd,
                            "before_run": self._label(arm, block)}
            print("plan spend cap: %.2f of %.2f USD of the whole plan spent; the next run could cost %.2f, stopping"
                  % (spent, plan.max_usd, self.args.max_run_usd))

    def _add_to_plan(self, rec):
        plan = getattr(self.args, "plan_ledger", None)
        if not plan:
            return
        try:
            plan.add(rec["spend"]["usd"], rec["run_id"])
        except planspend.PlanSpendError as e:
            self.cap_hit = {"reason": "plan-spend-unreadable", "detail": str(e), "after_run": rec["run_id"]}
            print("plan spend cap: %s, stopping" % e)

    def _run_planned(self, arm, block):
        a = self.args
        run_id = "%s-%s-%s-r%02d" % (a.suite_id, self.fx.name.lower(), arm.lower(), block)
        rec = self.run_one(arm, block, a.seed + block, run_id)
        self.write_record(rec)
        self.executed += 1
        self.spent += rec["spend"]["usd"]
        self._add_to_plan(rec)
        if _not_ok(rec):
            self.failed = True
        print("%s: %s, units %d/%d, %.4f USD, %.1f s%s" % (
            run_id, rec["outcome"], rec["metrics"]["units_completed"], rec["metrics"]["units_total"],
            rec["spend"]["usd"], rec["wall_s"], "" if rec["valid"] else " (INVALID: %s)" % rec["notes"]))
        why = _crash_reason(rec)
        if why:
            print("%s: why: %s" % (run_id, why))  # a crash's reason, not only the summary line (#1639)
        sys.stdout.flush()


def _call_key(meta):
    """What names one run.py call inside suite.json: its start time, fixture, arms and runs (no key is added to the file)."""
    return (meta.get("started"), meta.get("fixture"), tuple(meta.get("arms") or ()), meta.get("runs_per_arm"), meta.get("seed"))


def _not_ok(rec):
    """True when the run did not end ok or was not valid (the suite then exits 1)."""
    return rec["outcome"] != "ok" or not rec["valid"]


def _crash_reason(rec):
    """The notes of a valid run that did not end ok (a crash), else an empty value; an invalid run says why in its summary."""
    crashed = rec["outcome"] != "ok" and rec["valid"]
    return rec["notes"] if crashed else ""


def _absolute(path):
    """The path made absolute when it is relative (an absolute one is kept as given); None and "" stay as they are."""
    return os.path.abspath(path) if path and not os.path.isabs(path) else path


def _refuse(why):
    print("run.py: %s" % why, file=sys.stderr)
    return 2


def _unsafe_root(a):
    """Why --logs-dir or --tmp-root is refused (the harness makes directories in them and hides some), or None."""
    strict = a.driver == "claude" and a.isolation == "sandbox"
    problems = [isolation.validate_dir(v, w, strict) for v, w in ((a.logs_dir, "--logs-dir"), (a.tmp_root, "--tmp-root"))]
    return next((p for p in problems if p), None)


def _needs_klatch_bin(a):
    return any(x.startswith("K") for x in a.arm_list) and not a.klatch_bin and not a.dry_run


def _usage_problem(a):
    """Why the arguments are refused (exit 2), or None."""
    if a.runs < 1 or not a.arm_list:
        return "need at least one arm and one run"
    return _rerun_problem(a) or _missing_arm_problem(a) or _klatch_bin_problem(a)


def _filled(text):
    return bool((text or "").strip())


def _rerun_problem(a):
    """Why --supersedes and --rerun-reason are refused (they go together and mean one run of one arm), or None."""
    if a.supersedes is None and a.rerun_reason is None:
        return None
    if not _filled(a.supersedes) or not _filled(a.rerun_reason):
        return "--supersedes and --rerun-reason go together, and neither may be blank (a rerun records why the run was invalid)"
    if a.runs != 1 or len(a.arm_list) != 1:
        return "a rerun is one run of one arm: --runs 1 and a single --arm"
    return None


def _missing_arm_problem(a):
    missing = [arm for arm in a.arm_list if not os.path.exists(os.path.join(a.arms_dir, arm + ".md"))]
    return "no arm prompt %s.md in %s" % (missing[0], a.arms_dir) if missing else None


def _klatch_bin_problem(a):
    if _needs_klatch_bin(a):
        return "the K arms need --klatch-bin (the absolute path of the klatch binary)"
    return None


def route_problem(declared, env):
    """Why the environment does not fit the billing mode the approval declares (or None): names only, never a value.
    The message is built from literals and the two billing constants; neither the env nor the approval is formatted in."""
    actual = drivers.spend_route(env)
    want = drivers.declared_spend_route(declared)
    if actual is None:
        msg = ("no model credential in the environment: set ANTHROPIC_API_KEY (billing mode api) or "
               "CLAUDE_CODE_OAUTH_TOKEN from `claude setup-token` (billing mode subscription)")
        if want is not None:
            msg += "; the approval declares billing_mode " + want
        return msg
    if want is not None and want != actual:
        return ("the approval declares billing_mode " + want + " but the environment gives " + actual
                + " (an API key set means api, only CLAUDE_CODE_OAUTH_TOKEN set means subscription)")
    return None


def _claude_driver(a, fx):
    """(the real driver, None), or (None, why it is refused): real agents cost money and need the human's approval."""
    if not a.budget_approved_in:
        return None, ("real agents cost money; --budget-approved-in must name the budget approval file the human "
                      "made (SPEC section 8, approval.py). Without it only --driver fake runs.")
    if not a.model:
        return None, "--driver claude needs --model (a pinned model id)"
    if getattr(a, "committed_facts", False):
        return None, "--committed-facts is for the fake driver: real agents get hidden facts drawn from the run's seed (#1531)"
    try:
        a.max_run_usd, a.max_suite_usd = resolve_caps(a)
    except approval_mod.ApprovalError as e:
        return None, str(e)
    pilot_flag, baseline_flag = getattr(a, "unregistered_pilot", False), getattr(a, "unregistered_baseline", False)
    unregistered = pilot_flag or baseline_flag
    if pilot_flag and a.suite_id != PILOT_SUITE_ID:
        return None, ("--unregistered-pilot is only for the B1 pilot (suite id %s), not %r; every other paid run needs the signed "
                      "pre-registration" % (PILOT_SUITE_ID, a.suite_id))
    if baseline_flag and a.suite_id != BASELINE_SUITE_ID:
        return None, ("--unregistered-baseline is only for the exploratory M0 baseline (suite id %s), not %r; every other paid run "
                      "needs the signed pre-registration" % (BASELINE_SUITE_ID, a.suite_id))
    why = None if unregistered else preregister.problem(a.preregistration, fixture=fx)  # after the budget: a paid run needs both (#1466)
    if why:
        return None, why
    why = route_problem((a.approval or {}).get("billing_mode"), os.environ)
    if why:
        return None, why
    a.spend_route = drivers.spend_route(os.environ)
    a.prereg = (preregister.identity(a.preregistration) if not unregistered else
                {"section_sha256": None, "signed_by": None, "signed_on": None,
                 "status": ("unregistered pilot, not an M0 result (owner decision 2026-12-06)" if pilot_flag else
                            "unregistered exploratory baseline, no significance claim (owner decision 2026-12-06)")})
    return drivers.ClaudeDriver(a.claude_bin, a.model, a.max_turns, a.max_run_usd / len(fx.agents), a.klatch_bin), None


def _fake_driver(a, fx):
    script = a.fake_script or fx.fake_script
    if not script:
        return None, "the fixture has no fake script; give --fake-script"
    return drivers.FakeDriver(os.path.abspath(script), a.klatch_bin, a.room), None


def main(argv=None):
    a = parse_args(argv if argv is not None else sys.argv[1:])
    a.arm_list = [x for x in a.arm.split(",") if x]
    problem = heldout.problem(a)
    if problem:
        return _refuse(problem)
    heldout.apply(a)
    staged = None
    if a.draft_arms_dir:
        if a.driver == "claude":
            return _refuse("--draft-arms-dir is for the fake driver: a draft arm text is not approved and never runs with real agents (#1463)")
        try:
            staged = draftarms.merge(a.arms_dir, os.path.abspath(a.draft_arms_dir), os.path.join(tempfile.mkdtemp(prefix="cb-draft-arms-"), "arms"))
        except draftarms.DraftError as e:
            return _refuse(e)
        a.arms_dir = staged
        a.arm_text_version += "+draft"
    try:
        return _main(a)
    finally:
        if staged:
            shutil.rmtree(os.path.dirname(staged), ignore_errors=True)


def _main(a):
    problem = _usage_problem(a)
    if problem:
        return _refuse(problem)
    a.klatch_bin = _absolute(a.klatch_bin)
    problem = _unsafe_root(a)
    if problem:
        return _refuse(problem)
    try:
        fx = fixture_mod.Fixture(a.fixture, a.fixtures_dir, a.checks_dir, variant=a.variant)
    except (fixture_mod.FixtureError, KeyError) as e:
        return _refuse(e)
    plan = plan_runs(a.arm_list, a.runs, a.seed)
    if a.dry_run:
        return dry_run(a, fx, plan)
    a.tmp_root = os.path.realpath(a.tmp_root)
    try:
        guard_paths(os.path.join(a.tmp_root, "x"), os.path.join(a.tmp_root, "y"), a.tmp_root)
    except GuardError as e:
        return _refuse(e)
    staged = _stage_klatch(a)
    try:
        return _run_suite(a, fx, plan)
    finally:
        if staged:
            shutil.rmtree(staged, ignore_errors=True)


def _stage_klatch(a):
    """The agents get a copy of the binary (its directory is returned): no prompt names a path inside the repository (#1519)."""
    if not (a.klatch_bin and os.path.isfile(a.klatch_bin)):
        return None
    os.makedirs(a.tmp_root, exist_ok=True)
    a.bench_bin = a.bench_bin or storeexport.find_tool(a.klatch_bin, os.environ)  # found beside the original, before the copy
    a.klatch_bin, staged = isolation.stage_binary(a.klatch_bin, a.tmp_root)
    return staged


def isolation_problem(a, driver):
    """Why a real run cannot use the sandbox settings (Claude Code too old or unknown), or None."""
    if a.isolation != "sandbox" or driver.name == "fake":
        return None
    return isolation.version_problem(driver.version())


def _plan_problem(a):
    """Why the plan cap flags are refused (exit 2), or None: they go together, the cap is above 0, an approval file with a plan
    budget needs them, and the spend file must exist and be valid (never created or reset here)."""
    file, cap = getattr(a, "plan_spend_file", None), getattr(a, "max_plan_usd", None)
    needed = bool(a.approval and a.approval.get("plan_budget_usd") is not None)
    if file is None and cap is None and not needed:
        return None
    if file is None or cap is None:
        return ("--plan-spend-file and --max-plan-usd go together" + (" (the approval file has a plan budget, so a paid run needs both)"
                                                                       if needed else ""))
    if not cap > 0:
        return "--max-plan-usd must be above 0"
    try:
        planspend.load(file)
    except planspend.PlanSpendError as e:
        return str(e)
    return None


def _plan_exhausted(a):
    """The refusal text when the plan cannot take one more run of this call's per-run cap (exit 3), else None."""
    ledger = getattr(a, "plan_ledger", None)
    if not ledger or ledger.remaining() >= a.max_run_usd:
        return None
    return ("plan spend cap: %.2f of %.2f USD of the whole plan spent; one run of this call could cost %.2f, nothing started"
            % (ledger.spent(), ledger.max_usd, a.max_run_usd))


def _run_suite(a, fx, plan):
    driver, problem = (_claude_driver if a.driver == "claude" else _fake_driver)(a, fx)
    problem = problem or isolation_problem(a, driver) or _plan_problem(a) or canary_problem(a, fx)
    if problem:
        return _refuse(problem)
    if getattr(a, "plan_spend_file", None):
        a.plan_ledger = planspend.PlanLedger(a.plan_spend_file, a.max_plan_usd)
        stop = _plan_exhausted(a)
        if stop:
            print(stop)
            return 3
    try:
        return Suite(a, fx, driver, plan).go()
    except GuardError as e:
        return _refuse(e)


if __name__ == "__main__":
    sys.exit(main())
