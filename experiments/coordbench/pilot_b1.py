#!/usr/bin/env python3
"""Launch the B1 pilot on S4 (#1365), and refuse unless the human has made the pilot approval file.

    python3 experiments/coordbench/pilot_b1.py --pilot-approval FILE --model MODEL_ID [--dry-run]

This script makes no run by itself and has no default that spends money: it checks FILE, builds the one `run.py` command of
arms/PILOT.md, "B1 on S4", and hands it to run.py, which applies its own guards (the budget approval again, and the signed
pre-registration of SPEC section 15). FILE is the budget approval of approval.py (approved_by, approved_on, suite_budget_usd,
per_run_cap_usd, scope, models, expires_on; the human writes it at run time, outside the repository, and it is never committed)
plus four fields that bind it to this pilot and to the owner's condition of 2026-12-04 (ticket #1365):

  pilot_id                   must be exactly PILOT_ID, so an approval made for another pilot or suite cannot start this one
  other_sessions_closed_by   who closed the owner's other interactive Claude sessions (non-empty text)
  other_sessions_closed_on   the day they were closed, YYYY-MM-DD, and it must be today: a confirmation from an earlier day
                             is stale and the launch is refused
  billing_mode               "api" or "subscription" (#1365): how the agents are billed. It must match the environment (an
                             ANTHROPIC_API_KEY set means api; only CLAUDE_CODE_OAUTH_TOKEN, from `claude setup-token`, means
                             subscription) or the launch is refused. Only names are looked at, a value is never printed. The
                             USD caps stay as a proxy limit in subscription mode, where cost is an estimate, not billed

The caps are the file's (no --max-run-usd or --max-suite-usd is passed, so run.py takes the approval's numbers); the wall and
turn caps are the scenario file's (scenarios/s4.json, caps). Nothing here chooses a budget or a threshold. Exit codes: 0 the run
(or its dry run) ended 0, 2 refused here, otherwise run.py's own code."""
import argparse
import datetime
import json
import os
import subprocess
import sys

import approval
import drivers

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.append(os.path.dirname(HERE))  # experiments/, where the shared guard is
import orphan_guard  # noqa: E402
PILOT_ID = "b1-on-s4-1365"
SUITE_ID = "pilot-b1-s4-1365"
SCENARIO = "s4"
ARM = "B1"


class Refused(Exception):
    pass


def _text(d, key):
    v = d.get(key)
    if not isinstance(v, str) or not v.strip():
        raise Refused("pilot approval: %s must be non-empty text (the owner's condition of 2026-12-04: other interactive "
                      "sessions closed, see arms/PILOT.md)" % key)
    return v.strip()


def _sessions_closed_today(d, today, field="other_sessions_closed_on"):
    raw = _text(d, field)
    try:
        day = datetime.date.fromisoformat(raw) if len(raw) == 10 else None
    except ValueError:
        day = None
    if day is None:
        raise Refused("pilot approval: %s must be a date as YYYY-MM-DD, got %r" % (field, raw))
    if day != today:
        raise Refused("pilot approval: %s is %s and today is %s; the sessions are confirmed (or the waiver made) on the "
                      "day of the run, so the owner confirms again" % (field, day, today))


def _check_sessions(d, today):
    """The owner's condition of 2026-12-04 in one of two forms: the human's word that the other interactive sessions are closed
    (other_sessions_closed_by and _on), or, when the owner cannot close them (decision 2026-12-06), a same-day waiver
    (other_sessions_waived_by and _on). The waiver rests on the measurement of 2026-11-23: ListAgents lists only the sessions
    that share the pilot's own config directory, so a session outside it can neither reach nor be reached by a B1 agent."""
    if "other_sessions_waived_by" in d or "other_sessions_waived_on" in d:
        _text(d, "other_sessions_waived_by")
        _sessions_closed_today(d, today, field="other_sessions_waived_on")
        return
    _text(d, "other_sessions_closed_by")
    _sessions_closed_today(d, today)


def _claude_processes():
    """How many `claude` processes run now (comm name claude). A count only, for the waiver note; it reads no environment."""
    try:
        out = subprocess.run(["ps", "-axo", "comm="], capture_output=True, text=True, errors="replace", timeout=10).stdout
    except (OSError, subprocess.SubprocessError):
        return None
    return sum(1 for line in out.splitlines() if os.path.basename(line.strip()) == "claude")


def _write_waiver_note(d, logs_dir, sessions):
    n = sessions()
    seen = "%s other claude processes seen" % n if n is not None else "other claude processes not counted (ps failed)"
    os.makedirs(logs_dir, exist_ok=True)
    text = ("other interactive sessions: not closed, waived by %s on %s (owner decision 2026-12-06). %s. The pilot's agents share "
            "only their own config directory; ListAgents lists only sessions that share it (measured 2026-11-23).\n"
            % (d["other_sessions_waived_by"].strip(), d["other_sessions_waived_on"].strip(), seen))
    with open(os.path.join(logs_dir, "pilot-sessions.txt"), "w") as f:
        f.write(text)
    print("pilot_b1.py: " + text.strip(), file=sys.stderr)


def _check_spend_route(d, env):
    mode = d.get("billing_mode")
    if mode not in drivers.SPEND_ROUTES:
        raise Refused("pilot approval: billing_mode must be \"api\" or \"subscription\" (how the agents are billed, "
                      "arms/PILOT.md), the file has %r" % (mode,))
    actual = drivers.spend_route(env)
    if actual != mode:
        raise Refused("pilot approval: billing_mode is %s but the environment gives %s (api needs ANTHROPIC_API_KEY; "
                      "subscription needs CLAUDE_CODE_OAUTH_TOKEN and no API key)" % (mode, actual or "no credential"))


def check(path, model, today=None, env=None):
    """The approval's fields as a dict, or Refused (a sentence that says what to do)."""
    today = today or datetime.date.today()
    env = os.environ if env is None else env
    try:
        approval.load(path, model, None, None, None, today=today)
    except approval.ApprovalError as e:
        raise Refused(str(e))
    with open(path) as f:
        d = json.load(f)
    if d.get("pilot_id") != PILOT_ID:
        raise Refused("pilot approval: pilot_id must be %r (this launcher runs only that pilot), the file has %r"
                      % (PILOT_ID, d.get("pilot_id")))
    _check_sessions(d, today)
    if d.get("pilot_without_preregistration", False) is not True and "pilot_without_preregistration" in d:
        raise Refused("pilot approval: pilot_without_preregistration must be exactly true (owner decision 2026-12-06: the "
                      "pilot is not an M0 result) or absent, the file has %r" % (d["pilot_without_preregistration"],))
    _check_spend_route(d, env)
    return d


def scenario_caps(scenarios_dir=None):
    with open(os.path.join(scenarios_dir or os.path.join(HERE, "scenarios"), SCENARIO + ".json")) as f:
        s = json.load(f)
    return s["fixture"], s["caps"]


def build_command(d, model, approval_path, logs_dir, claude_bin, arm_text_version, preregistration, dry_run):
    fixture, caps = scenario_caps()
    argv = [sys.executable, os.path.join(HERE, "run.py"), "--fixture", fixture, "--suite-id", SUITE_ID, "--arm", ARM,
            "--runs", "1", "--driver", "claude", "--model", model, "--claude-bin", claude_bin, "--logs-dir", logs_dir,
            "--max-turns", str(caps["max_turns_per_agent"]), "--wall-s", str(caps["wall_s"]),
            "--arm-text-version", arm_text_version, "--budget-approved-in", approval_path]
    if preregistration:
        argv += ["--preregistration", preregistration]
    if d.get("pilot_without_preregistration") is True:
        argv.append("--unregistered-pilot")
    if dry_run:
        argv.append("--dry-run")
    return argv


def launch(cmd):
    """Run run.py to its end; it does not outlive this launcher (#2941), so a killed launcher spends nothing more."""
    return orphan_guard.run(cmd).returncode


def main(argv=None, runner=None, today=None, env=None, sessions=None):
    ap = argparse.ArgumentParser(description="launch the B1 pilot on S4 (#1365); refuses without the human's approval file")
    ap.add_argument("--pilot-approval", metavar="FILE", help="the approval file the human made (see this file's docstring)")
    ap.add_argument("--model", required=True, help="the agent model id; it must be listed in the approval's models")
    ap.add_argument("--claude-bin", default="claude")
    ap.add_argument("--logs-dir", default=os.path.join(os.environ.get("TMPDIR", "/tmp"), "coordbench-pilot-logs"))
    ap.add_argument("--arm-text-version", default="proposed-2")
    ap.add_argument("--preregistration", metavar="FILE", help="passed to run.py (default: its results/preregistration.json)")
    ap.add_argument("--dry-run", action="store_true", help="pass --dry-run to run.py (the plan and the range, nothing starts)")
    a = ap.parse_args(argv)
    try:
        if not a.pilot_approval:
            raise Refused("the B1 pilot spends money: --pilot-approval FILE (the approval the human made, arms/PILOT.md) is required")
        d = check(a.pilot_approval, a.model, today, env)
    except Refused as e:
        print("pilot_b1.py: refused: %s" % e, file=sys.stderr)
        return 2
    if "other_sessions_waived_by" in d and not a.dry_run:
        _write_waiver_note(d, a.logs_dir, sessions or _claude_processes)
    cmd = build_command(d, a.model, a.pilot_approval, a.logs_dir, a.claude_bin, a.arm_text_version, a.preregistration, a.dry_run)
    return (runner or launch)(cmd)


if __name__ == "__main__":
    sys.exit(main())
