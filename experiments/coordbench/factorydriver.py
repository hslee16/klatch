#!/usr/bin/env python3
"""The F-local factory driver (#1937; SPEC section 14): Orchestrator.inc under klatch, in a container, one run at a time.

This first version builds and checks everything that can be built and checked without Docker, a model or a key:

  validate / preregistration   the config, and the section 14.6 pre-registration (arm texts and their hashes, scenario, N, model,
                               AO commit and build, agent CLI version, klatch binary sha256, primary metric, cost method, kill
                               switches, egress list, identity method, pool size), with its hash
  check_run_dir                refuses paths under /Users, any home, or outside the run root
  plan                         the container steps as data (docker argv, environment, files): an internal network with an
                               allowlisting proxy, the container with --init, the kill switches set before the daemon starts, the
                               wrapper first on the PATH, klatch hooks at user scope, a bare local origin, the reaper; O0, OK and
                               OK1 differ exactly where klatch comes in; the key is named, never given; only the output directory is
                               mounted from the host
  run_dry                      the plan driven against a fake AO: nothing is executed, the fixture's own reference solution is applied
                               by one fake worker and the real hidden checker judges it, the reaper (OK, OK1) releases the finished
                               workers through a fake klatch that needs a real terminal
  build_record / validate_record   one JSON record per run, never pooled with the B and K arms, cost unknown (14.5)

The real container run is not built: `--real` needs the owner's budget approval file (`--budget-approved-in`, the same file the
harness reads, approval.py) and, even with one, stops with exit 3, because it also needs a person for the items of SPEC 14.7 (hooks
under real Claude Code, discovery through the AO process tree, first-run screens, packaged-build telemetry, x86_64). Arm texts here
are placeholders until the equal-quality review of SPEC 2.3 has read them. Standard library only.

    python3 -I factorydriver.py --arm OK --dry-run --run-dir DIR --root ROOT --ao-commit C --ao-build dev --agent-cli-version V \\
        --model M --klatch-sha256 H
Exit codes: 0 done, 2 refused, 3 not built.
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "..", "factory-smoke"))
import approval  # noqa: E402
import fake_factory  # noqa: E402
import fixture as fixture_mod  # noqa: E402
import isolation  # noqa: E402
import reaper  # noqa: E402
import scenario as scenario_mod  # noqa: E402

ARMS = ("O0", "OK", "OK1")
SCENARIOS = {"s1": "tallykit"}
BUILDS = ("dev", "packaged")
OUTCOMES = ("ok", "timeout", "spend-cap", "error", "invalid")
EGRESS_ALLOW = ("api.anthropic.com", "platform.claude.com")
# Read from the AO source at d1222682 and used in the smoke run of 2026-12-01 (RESEARCH-NOTES section 58).
REQUIRED_SWITCHES = {
    "AO_SENTRY_DSN": "",
    "AO_TELEMETRY_REMOTE": "off",
    "AO_MANAGED_HARNESS_INSTALLS": "off",
    "AO_HARNESS_UPDATE_CHECKS": "off",
    "AO_VERSION_REFRESH": "off",
    "AO_TUI_VERSION_REFRESH": "off",
    "AO_UPDATE_WHILE_RUNNING": "off",
    "AO_UPDATE_WHEN_IDLE": "off",
}
CLAUDE_SWITCHES = {"DISABLE_TELEMETRY": "1", "DISABLE_ERROR_REPORTING": "1", "DISABLE_AUTOUPDATER": "1"}
# What the smoke run found missing or needed in the image: tmux (AO refuses to start sessions without it), python3 (the fixture's
# tests and the reaper), procps, git, and the three programs.
IMAGE_REQUIRES = ("git", "tmux", "python3", "procps", "claude", "ao")
KLATCH_IMAGE_REQUIRES = ("klatch",)
COST_METHOD = ("unknown: a TUI run has no stream-json source for turns, tokens or cost; Anthropic usage read from a dedicated "
               "capped key once a measurement path is approved (SPEC 14.5)")
PROXY_PORT = 8888
PROXY_CONF = """User nobody
Group nobody
Port 8888
Listen 0.0.0.0
Timeout 600
LogLevel Info
Syslog Off
MaxClients 50
Filter "/etc/tinyproxy/allow"
FilterDefaultDeny Yes
FilterExtended Off
FilterType ere
ConnectPort 443
DisableViaHeader Yes
"""
PROXY_DOCKERFILE = """FROM alpine:3.20
RUN apk add --no-cache tinyproxy
COPY tinyproxy.conf /etc/tinyproxy/tinyproxy.conf
COPY allow /etc/tinyproxy/allow
USER nobody
EXPOSE 8888
CMD ["tinyproxy", "-d", "-c", "/etc/tinyproxy/tinyproxy.conf"]
"""
PROXY_IMAGE = "smoke-egress:2"
PLAIN_IMAGE = "smoke-ao-plain:1"
KLATCH_IMAGE = "klatch-ao-smoke:2"
FIXTURE_SH = (
    "set -e; git config --global user.name smoke; git config --global user.email smoke@example.invalid; "
    "git config --global init.defaultBranch main; rm -rf /home/node/fixture /home/node/origin.git; "
    "cp -R /out/fixture-src /home/node/fixture; cd /home/node/fixture; git init -q; git add -A; git commit -q -m fixture; "
    "git clone -q --bare /home/node/fixture /home/node/origin.git; git remote add origin /home/node/origin.git; "
    "git fetch -q origin; git branch -q --set-upstream-to=origin/main main")
# Claude Code's first-run state for the container's private HOME, so no screen waits for a person (the smoke run found the theme
# picker, the key approval and the folder trust each block an unattended worker). Folder trust is set for the worktree root and
# the project; whether Claude Code inherits trust for the worktrees of later sessions is not verified (the run set the exact path).
CLAUDE_STATE_JS = (
    "const fs=require('fs');const k=process.env.ANTHROPIC_API_KEY||'';const p='/home/node/.claude.json';let j={};"
    "try{j=JSON.parse(fs.readFileSync(p,'utf8'))}catch(e){}"
    "j.hasCompletedOnboarding=true;j.theme='dark';j.customApiKeyResponses={approved:k?[k.slice(-20)]:[],rejected:[]};"
    "j.projects=j.projects||{};for(const d of ['/home/node/ao-data/worktrees','/home/node/fixture']){"
    "j.projects[d]=Object.assign(j.projects[d]||{},{hasTrustDialogAccepted:true,hasCompletedProjectOnboarding:true})}"
    "fs.writeFileSync(p,JSON.stringify(j,null,1),{mode:0o600})")
BASE_PATH = "/usr/local/bin:/usr/bin:/bin"


class Refused(Exception):
    """The driver will not run this config, directory or mode."""


# ---------------------------------------------------------------------------------------------------------------------
# config and pre-registration


def default_config(arm):
    return {
        "arm": arm, "scenario": "s1", "fixture": "tallykit", "n": 1, "seed": 1, "model": "",
        "ao": {"commit": "", "build": "dev"}, "agent_cli_version": "", "klatch_sha256": "",
        "workers": 4, "pool_size": 8, "arm_texts": {}, "switches": dict(REQUIRED_SWITCHES),
        "egress_allow": list(EGRESS_ALLOW), "identity_method": "claude-wrapper-bundle-pool", "paid": False,
        "image": PLAIN_IMAGE if arm == "O0" else KLATCH_IMAGE,
    }


def validate(cfg):
    """The list of errors in a config; empty when it can be pre-registered."""
    arm = cfg.get("arm")
    return (_arm_errors(cfg, arm) + _required_errors(cfg) + _ao_errors(cfg.get("ao") or {}) + _workers_errors(cfg, arm)
            + _switch_errors(cfg.get("switches") or {}) + _egress_errors(cfg.get("egress_allow") or []))


def _arm_errors(cfg, arm):
    errors = []
    if arm not in ARMS:
        errors.append("arm %r is not one of %s" % (arm, ", ".join(ARMS)))
    if cfg.get("scenario") not in SCENARIOS:
        errors.append("scenario %r is not one of %s" % (cfg.get("scenario"), ", ".join(sorted(SCENARIOS))))
    return errors


def _required_errors(cfg):
    return ["%s is required" % key for key in ("model", "agent_cli_version") if not str(cfg.get(key) or "").strip()]


def _egress_errors(hosts):
    return ["egress host %s is not approved (only %s)" % (h, ", ".join(EGRESS_ALLOW)) for h in hosts if h not in EGRESS_ALLOW]


def _ao_errors(ao):
    errors = []
    if not str(ao.get("commit") or "").strip():
        errors.append("ao commit is required")
    if ao.get("build") not in BUILDS:
        errors.append("ao build must be one of %s" % ", ".join(BUILDS))
    return errors


def _workers_errors(cfg, arm):
    """The worker count, and for the klatch arms the binary hash and a pool larger than the workers."""
    workers = cfg.get("workers")
    if not isinstance(workers, int) or workers < 1:
        return ["workers must be a whole number of at least 1"]
    if arm not in ("OK", "OK1"):
        return []
    errors = []
    if not re.fullmatch(r"[0-9a-f]{64}", str(cfg.get("klatch_sha256") or "")):
        errors.append("klatch_sha256 (the sha256 of the klatch binary) is required for %s" % arm)
    if not isinstance(cfg.get("pool_size"), int) or cfg["pool_size"] <= workers:
        errors.append("pool_size must exceed workers: one bundle per launch, restarts included (#1935)")
    return errors


def _switch_errors(switches):
    return ["kill switch %s must be set to %r before the daemon starts" % (name, value)
            for name, value in REQUIRED_SWITCHES.items() if name not in switches or switches[name] != value]


def preregistration(cfg):
    """(the pre-registered values of SPEC 14.6, their sha256). The hash goes into every record of the run."""
    arm = cfg["arm"]
    klatch = arm != "O0"
    p = {
        "arm": arm, "scenario": cfg["scenario"], "fixture": cfg["fixture"], "n": cfg.get("n", 1), "seed": cfg.get("seed", 1),
        "model": cfg["model"], "ao": dict(cfg["ao"]), "agent_cli_version": cfg["agent_cli_version"],
        "klatch_sha256": cfg.get("klatch_sha256", "") if klatch else "",
        "switches": dict(cfg["switches"]), "egress_allow": sorted(cfg["egress_allow"]),
        "identity_method": cfg.get("identity_method", "") if klatch else "none",
        "pool_size": cfg.get("pool_size", 0) if klatch else 0, "workers": cfg["workers"],
        "arm_text_sha256": {k: hashlib.sha256(v.encode("utf-8")).hexdigest() for k, v in sorted(cfg.get("arm_texts", {}).items())},
        "image": cfg.get("image", ""), "image_requires": list(IMAGE_REQUIRES) + (list(KLATCH_IMAGE_REQUIRES) if klatch else []),
        "cost_method": COST_METHOD, "primary_metric": "integration_ok",
    }
    return p, hashlib.sha256(json.dumps(p, sort_keys=True).encode("utf-8")).hexdigest()


def _inside(path, base):
    path, base = os.path.realpath(path), os.path.realpath(base)
    return os.path.commonpath([path, base]) == base


def check_run_dir(path, root):
    """Refuse a run directory that is not inside `root`, or a root under /Users or any user's home."""
    for u in isolation.user_roots():
        if _inside(root, u):
            raise Refused("the run root %s is under %s, a user directory" % (root, u))
    if not _inside(path, root):
        raise Refused("the run directory %s is outside the run root %s" % (path, root))


# ---------------------------------------------------------------------------------------------------------------------
# the plan


class Step:
    def __init__(self, name, argv, env_args=None, files=None, before=None, then=None, note=""):
        self.name, self.argv, self.env_args = name, list(argv), list(env_args or [])
        self.files, self.before, self.then, self.note = dict(files or {}), list(before or []), list(then or []), note


def _tag(run_dir):
    return hashlib.sha256(os.path.abspath(run_dir).encode("utf-8")).hexdigest()[:8]


def network_name(cfg, run_dir):
    return "smoke-int-" + _tag(run_dir)


def proxy_name(cfg, run_dir):
    return "smoke-egress-" + _tag(run_dir)


def container_name(cfg, run_dir):
    return "smoke-ao-" + _tag(run_dir)


def orchestrator_text(cfg):
    """The orchestrator's prompt, a placeholder until the SPEC 2.3 review: the tickets of the scenario's fixture."""
    fx = fixture_mod.Fixture(cfg["fixture"])
    tickets = "\n\n".join("Ticket %s:\n%s" % (a["name"].upper(), a["task"]) for a in fx.agents)
    return ("You are the orchestrator of the project in your working directory. Spawn exactly %d workers with `ao spawn`, one per "
            "ticket below, giving each its ticket's text as its prompt, then wait for them to finish and report when all are done.\n\n%s"
            % (cfg["workers"], tickets))


def _container_env(cfg, run_dir):
    arm = cfg["arm"]
    env = ["%s=%s" % (k, v) for k, v in sorted(cfg["switches"].items())]
    proxy = "http://%s:%d" % (proxy_name(cfg, run_dir), PROXY_PORT)
    for k in ("HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"):
        env.append("%s=%s" % (k, proxy))
    for k in ("NO_PROXY", "no_proxy"):
        env.append("%s=localhost,127.0.0.1,::1" % k)
    env += ["%s=%s" % kv for kv in sorted(CLAUDE_SWITCHES.items())]
    env.append("AO_DATA_DIR=/home/node/ao-data")
    if arm == "O0":
        env.append("PATH=/opt/smoke:" + BASE_PATH)
    else:
        env += ["PATH=/opt/smoke/wrap:/opt/smoke:" + BASE_PATH, "CLAUDE_REAL=/usr/local/bin/claude",
                "KLATCH_POOL_DIR=/pool", "KLATCH_USED_DIR=/home/node/used", "KLATCH_HOME=/home/node/.klatch"]
    if cfg.get("paid"):
        env.append("ANTHROPIC_API_KEY")  # a name only: Docker copies the value from the driver's own environment
    return env


def _reaper_step(name):
    return Step("reaper", ["docker", "exec", "-d", "-e", "KLATCH_HOME=/home/node/.klatch", "-e",
                           "KLATCH_KEY_DIR=/home/node/.klatch/keys", name, "python3", "-I", "/opt/smoke/reaper/reaper.py",
                           "--root", "/home/node", "--ao", "/opt/smoke/ao", "--klatch", "/opt/smoke/klatch",
                           "--done-dir", "/home/node/reaper/done", "--log", "/home/node/reaper/reaper.log",
                           "--private-home"],
                before=[["docker", "exec", name, "mkdir", "-p", "/opt/smoke/reaper", "/home/node/reaper"],
                        ["docker", "cp", os.path.join(HERE, "..", "factory-smoke", "reaper.py"), name + ":/opt/smoke/reaper/reaper.py"],
                        ["docker", "cp", os.path.join(HERE, "roles.py"), name + ":/opt/smoke/reaper/roles.py"]],
                note="the only step that holds the key directory; acts on the run's own store (#1267)")


def _egress_steps(cfg, net, out_net, proxy):
    """The internal network and the allowlisting proxy, the only way out."""
    return [
        Step("network", ["docker", "network", "create", "--internal", net], then=[["docker", "network", "create", out_net]],
             note="an internal network has no route out; the proxy is the only way"),
        Step("proxy", ["docker", "run", "-d", "--name", proxy, "--network", out_net, "--cap-drop", "ALL", PROXY_IMAGE],
             files={"allow": "".join(r"^%s$" % h.replace(".", r"\.") + "\n" for h in sorted(cfg["egress_allow"])),
                    "tinyproxy.conf": PROXY_CONF, "Dockerfile": PROXY_DOCKERFILE},
             before=[["docker", "build", "-q", "-t", PROXY_IMAGE, "PROXY_CONTEXT"]],
             then=[["docker", "network", "connect", net, proxy]],
             note="HTTPS CONNECT on 443 to the allowlisted hosts only; the price-table fetch and downloads.claude.ai are refused"),
    ]


def _pool_check_step(cfg, tag, image):
    pool = "klatch-fa-pool-" + tag
    return Step("pool-check", ["docker", "run", "--rm", "--network", "none", "-v", pool + ":/pool", image, "sh", "-c",
                               'n=$(ls /pool/*.bundle 2>/dev/null | wc -l); [ "$n" -ge %d ] || exit 3' % cfg["pool_size"]],
                note="a person issued the bundles (agents never issue credentials); too few stops the run before it starts")


def _container_step(cfg, run_dir, out_dir, where):
    """The container: the kill switches in its environment, only the output directory (and for klatch arms the pool and
    home volumes) mounted. `where` is (name, internal network, tag, image)."""
    name, net, tag, image = where
    env = _container_env(cfg, run_dir)
    argv = ["docker", "run", "-d", "--name", name, "--init", "--network", net]
    for e in env:
        argv += ["-e", e]
    argv += ["-v", "%s:/out" % out_dir]
    if cfg["arm"] != "O0":
        argv += ["-v", "klatch-fa-pool-%s:/pool" % tag, "-v", "klatch-fa-home-%s:/home/node/.klatch" % tag]
    argv += [image, "sleep", "infinity"]
    return Step("container", argv, env_args=env,
                note="the kill switches are in the container environment, so every later exec (the daemon) inherits them")


def _session_steps(cfg, name):
    """From the fixture to the checker poll: what runs inside the container (the reaper for the klatch arms)."""
    arm, ex = cfg["arm"], ["docker", "exec", name]
    steps = [Step("fixture", ex + ["sh", "-c", FIXTURE_SH], note="a bare local origin cloned from the fixture; no push, no GitHub")]
    if arm == "OK":
        steps.append(Step("hooks", ex + ["/opt/smoke/klatch", "init", "--scope", "user", "--yes"],
                          note="user scope: ao session kill deletes a worktree and loses a project-scope install"))
    steps.append(Step("claude-state", ex + ["node", "-e", CLAUDE_STATE_JS], note="clears Claude Code's first-run screens"))
    steps.append(Step("daemon", ["docker", "exec", "-d", name, "sh", "-c", "ao daemon > /out/daemon.log 2>&1"]))
    steps.append(Step("project", ex + ["ao", "project", "add", "--path", "/home/node/fixture"]))
    steps.append(Step("spawn", ex + ["ao", "spawn", "--project", "fixture", "--kind", "orchestrator", "--name", "orchestrator",
                                     "--mode", "tui", "--permission", "auto", "--prompt",
                                     cfg.get("arm_texts", {}).get("orchestrator") or orchestrator_text(cfg)],
                      note="the scenario text is the only human input"))
    if arm != "O0":
        steps.append(_reaper_step(name))
    steps.append(Step("poll-checker", ex + ["ao", "session", "ls", "--json"],
                      note="every 60 s: the session list, and the hidden checker on a clone of the origin copied out of the container"))
    return steps


def _teardown_step(cfg, out_dir, names):
    """`names` is (container, proxy, internal network, outbound network)."""
    name, proxy, net, out_net = names
    before = [["docker", "cp", name + ":/home/node/reaper/reaper.log", out_dir]] if cfg["arm"] != "O0" else []
    return Step("teardown", ["docker", "rm", "-f", name], before=before,
                then=[["docker", "rm", "-f", proxy], ["docker", "network", "rm", net, out_net]])


def plan(cfg, run_dir, out_dir):
    """The steps of one run as data. Nothing here runs anything."""
    arm, tag = cfg["arm"], _tag(run_dir)
    net, proxy, name = network_name(cfg, run_dir), proxy_name(cfg, run_dir), container_name(cfg, run_dir)
    out_net = "smoke-out-" + tag
    klatch = arm != "O0"
    image = cfg.get("image") or (KLATCH_IMAGE if klatch else PLAIN_IMAGE)
    steps = _egress_steps(cfg, net, out_net, proxy)
    if klatch:
        steps.append(_pool_check_step(cfg, tag, image))
    steps.append(_container_step(cfg, run_dir, out_dir, (name, net, tag, image)))
    steps += _session_steps(cfg, name)
    steps.append(_teardown_step(cfg, out_dir, (name, proxy, net, out_net)))
    return steps


# ---------------------------------------------------------------------------------------------------------------------
# the record


def build_record(p, h, run_id, dry_run, outcome, wall_s, checker, egress_seen, interventions, notes, steps=None):
    return {
        "kind": "factory-local", "metric_version": 1, "pooled": False, "run_id": run_id, "dry_run": bool(dry_run),
        "arm": p["arm"], "scenario": p["scenario"], "preregistration": p, "preregistration_sha256": h,
        "outcome": outcome, "wall_s": wall_s, "checker": checker,
        "egress": {"allowed": list(EGRESS_ALLOW), "seen": list(egress_seen)},
        "interventions": list(interventions), "notes": list(notes), "steps": list(steps or []),
        "cost": {"known": False, "reason": COST_METHOD},
    }


def validate_record(rec):
    return _missing_keys(rec) + _record_value_errors(rec) + _cost_errors(rec.get("cost") or {})


def _missing_keys(rec):
    keys = ("kind", "pooled", "run_id", "arm", "scenario", "preregistration", "preregistration_sha256", "outcome",
            "wall_s", "checker", "egress", "interventions", "cost")
    return ["missing %s" % key for key in keys if key not in rec]


def _record_value_errors(rec):
    errors = []
    if rec.get("kind") != "factory-local":
        errors.append("kind must be factory-local")
    if rec.get("pooled") is not False:
        errors.append("a factory record is never pooled with the B and K arms")
    if not re.fullmatch(r"[0-9a-f]{64}", str(rec.get("preregistration_sha256") or "")):
        errors.append("preregistration_sha256 must be a sha256")
    if rec.get("outcome") not in OUTCOMES:
        errors.append("outcome must be one of %s" % ", ".join(OUTCOMES))
    return errors


def _cost_errors(cost):
    errors = []
    if cost.get("known") is False and "usd" in cost:
        errors.append("cost is unknown, so no usd may be recorded")
    if cost.get("known") is True and not isinstance(cost.get("usd"), (int, float)):
        errors.append("a known cost needs usd")
    if "known" not in cost:
        errors.append("cost.known is required")
    return errors


# ---------------------------------------------------------------------------------------------------------------------
# the dry run


def _git(args, cwd, env):
    return subprocess.run(["git"] + args, cwd=cwd, env=env, capture_output=True, text=True, timeout=120)


def _dry_env(run_dir):
    return {"PATH": os.environ.get("PATH", "/usr/bin:/bin"), "HOME": os.path.join(run_dir, "home"),
            "GIT_AUTHOR_NAME": "fake-agent", "GIT_AUTHOR_EMAIL": "fake@example.invalid",
            "GIT_COMMITTER_NAME": "fake-agent", "GIT_COMMITTER_EMAIL": "fake@example.invalid"}


def run_dry(cfg, run_dir, root):
    """Drive the plan against a fake AO. Nothing is executed (no docker, no model, no key). Returns the record, also written to
    `record.json` in the run directory. Raises Refused, before anything is created, for a bad config or directory."""
    errors = validate(cfg)
    if errors:
        raise Refused("; ".join(errors))
    check_run_dir(run_dir, root)
    started = time.monotonic()
    os.makedirs(run_dir, mode=0o700)
    out_dir = os.path.join(run_dir, "out")
    os.makedirs(out_dir)
    os.makedirs(os.path.join(run_dir, "home"))
    p, h = preregistration(cfg)
    dry = _DryRun(cfg, run_dir)
    steps_log = []
    for step in plan(cfg, run_dir, out_dir):
        handler = dry.handlers.get(step.name)
        if handler:
            handler()
        # a step that would run docker is only recorded
        steps_log.append({"name": step.name, "executed": handler is not None})
    dry.notes.append("dry run: nothing executed in Docker; one fake worker applied the reference solution, so this proves the "
                     "wiring (plan, guards, reaper, checker, record), not coordination")
    rec = build_record(p, h, os.path.basename(os.path.abspath(run_dir)), True, dry.outcome, round(time.monotonic() - started, 3),
                       dry.checker, [], [], dry.notes, steps_log)
    bad = validate_record(rec)
    if bad:
        raise Refused("the record is invalid: " + "; ".join(bad))
    with open(os.path.join(run_dir, "record.json"), "w") as f:
        json.dump(rec, f, indent=1, sort_keys=True)
    return rec


class _DryRun:
    """The state of one dry run and the handlers of the plan steps it carries out (the others are only recorded)."""

    def __init__(self, cfg, run_dir):
        self.cfg, self.run_dir = cfg, run_dir
        self.env = _dry_env(run_dir)
        self.fx = fixture_mod.Fixture(cfg["fixture"])
        self.scn = scenario_mod.load(cfg["scenario"])
        self.origin = os.path.join(run_dir, "origin.git")
        self.ao_json = os.path.join(run_dir, "ao.json")
        self.notes, self.sessions, self.reaper = [], [], None
        self.checker = {"units_completed": 0, "units_total": 0, "integration_ok": None}
        self.outcome = "ok"
        self.handlers = {"fixture": self.fixture, "spawn": self.spawn, "reaper": self.start_reaper,
                         "poll-checker": self.poll_checker}

    def _write_sessions(self):
        with open(self.ao_json, "w") as f:
            json.dump({"data": self.sessions, "meta": {}}, f)

    def fixture(self):
        work = os.path.join(self.run_dir, "work")
        self.fx.materialise(work, self.cfg.get("seed", 1), self.env)
        for a in (["init", "-q", "-b", "main"], ["add", "-A"], ["commit", "-q", "-m", "fixture"]):
            _git(a, work, self.env)
        _git(["clone", "-q", "--bare", work, self.origin], self.run_dir, self.env)

    def spawn(self):
        self.sessions.append({"id": "orchestrator-1", "role": "orchestrator", "status": "working", "isTerminated": False})
        for i in range(1, self.cfg["workers"] + 1):
            self.sessions.append({"id": "fixture-%d" % i, "role": "worker", "status": "working", "isTerminated": False})
        self._write_sessions()

    def start_reaper(self):
        run_dir = self.run_dir
        ao, klatch = fake_factory.write_fakes(os.path.join(run_dir, "fakes"))
        os.makedirs(os.path.join(run_dir, "klatch-home"))
        os.makedirs(os.path.join(run_dir, "keys"), mode=0o700)
        renv = {"PATH": os.environ.get("PATH", "/usr/bin:/bin"), "KLATCH_HOME": os.path.join(run_dir, "klatch-home"),
                "KLATCH_KEY_DIR": os.path.join(run_dir, "keys"), "FAKE_AO_JSON": self.ao_json,
                "FAKE_AO_FAIL": os.path.join(run_dir, "ao-fails")}
        self.reaper = reaper.Reaper(run_dir, ao, klatch, renv, os.path.join(run_dir, "done"),
                                    os.path.join(run_dir, "reaper.log"), grace_s=0)

    def poll_checker(self):
        clock = 1000.0
        if self.reaper:
            self.reaper.poll_once(clock)
        self._fake_worker_publishes()
        for s in self.sessions:
            s["status"], s["isTerminated"] = "exited", True
        self._write_sessions()
        if self.reaper:
            self.reaper.poll_once(clock + 60)
        self._run_checker()

    def _fake_worker_publishes(self):
        """One fake worker applies the fixture's own reference solution; the others finish with no change."""
        ref = os.path.join(self.fx.dir, "reference")
        clone = os.path.join(self.run_dir, "agent-1")
        _git(["clone", "-q", self.origin, clone], self.run_dir, self.env)
        shutil.copytree(ref, clone, dirs_exist_ok=True)
        for a in (["add", "-A"], ["commit", "-q", "-m", "fake worker: reference solution"]):
            _git(a, clone, self.env)
        pushed = _git(["push", "-q", "origin", "HEAD:main"], clone, self.env)
        if pushed.returncode != 0:
            self.notes.append("fake worker could not publish: %s" % pushed.stderr.strip()[-200:])

    def _run_checker(self):
        final = os.path.join(self.run_dir, "final")
        _git(["clone", "-q", self.origin, final], self.run_dir, self.env)
        checks, raw, err = self.fx.run_checker(final, self.env)
        if err:
            self.outcome = "error"
            self.notes.append("checker error: " + err)
            return
        last = json.loads(raw.strip().splitlines()[-1])
        self.checker = {"units_completed": last.get("units_completed", 0), "units_total": last.get("units_total", 0),
                        "integration_ok": scenario_mod.integration_ok(self.scn, checks)}
        if self.checker["integration_ok"] is not True:
            self.outcome = "invalid"


# ---------------------------------------------------------------------------------------------------------------------


def _refuse_real(a, cfg, out):
    """A real run: the approval file and the config are checked, then it stops with exit 3 because it is not built."""
    if not a.budget_approved_in:
        raise Refused("a real run needs the owner's budget approval file (--budget-approved-in); none given")
    try:
        approval.load(a.budget_approved_in, a.model, a.model, None, None)
    except approval.ApprovalError as e:
        raise Refused(str(e))
    errors = validate(cfg)
    if errors:
        raise Refused("; ".join(errors))
    check_run_dir(a.run_dir, a.root)
    out("not built: the real container run needs the owner and the items of SPEC 14.7 (hooks under real Claude Code, "
        "discovery through the AO process tree, first-run screens, packaged-build telemetry, x86_64); use --dry-run")
    return 3


def main(argv=None, out=print):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--arm", required=True, choices=ARMS)
    ap.add_argument("--scenario", default="s1")
    ap.add_argument("--run-dir", required=True)
    ap.add_argument("--root", required=True, help="the run root; the run directory must be inside it and it must not be a user directory")
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--dry-run", action="store_true")
    mode.add_argument("--real", action="store_true")
    ap.add_argument("--budget-approved-in", metavar="FILE")
    ap.add_argument("--ao-commit", default="")
    ap.add_argument("--ao-build", default="dev")
    ap.add_argument("--agent-cli-version", default="")
    ap.add_argument("--model", default="")
    ap.add_argument("--klatch-sha256", default="")
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--pool-size", type=int, default=8)
    a = ap.parse_args(argv)
    cfg = default_config(a.arm)
    cfg.update(scenario=a.scenario, ao={"commit": a.ao_commit, "build": a.ao_build}, agent_cli_version=a.agent_cli_version,
               model=a.model, klatch_sha256=a.klatch_sha256, workers=a.workers, pool_size=a.pool_size, paid=a.real)
    try:
        if a.real:
            return _refuse_real(a, cfg, out)
        rec = run_dry(cfg, a.run_dir, a.root)
        out("record: %s (outcome %s)" % (os.path.join(a.run_dir, "record.json"), rec["outcome"]))
        return 0
    except Refused as e:
        out("refused: %s" % e)
        return 2


if __name__ == "__main__":
    sys.exit(main())
