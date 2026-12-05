"""Agent drivers: how one agent of a team is started (SPEC 2.1).

A driver turns (agent name, arm, prompt, working directory) into an argv and an environment. The harness starts the
process, tails its stdout as stream-json and never speaks to it again. Two drivers:

  fake    a scripted deterministic agent (fake_agent.py) that edits files and runs git and klatch commands from a JSON
          script, with configurable failures. No model, no network, no spend: the whole harness runs in CI-light tests.
  claude  headless `claude -p` sessions with the model id from the config. The harness tests only build the command
          and parse recorded output; a real run needs the human's budget approval (run.py enforces a flag for it).

Environment rule for both: an allowlist, never a copy of the harness environment. The model credential is passed only
to the claude driver, and only if the harness environment has it; it is never printed or written anywhere.
"""
import json
import os
import re
import sys

import isolation as isolation_mod

HERE = os.path.dirname(os.path.abspath(__file__))
BASE_ENV_KEYS = ("PATH", "LANG", "LC_ALL", "TERM")
GIT_TOOLS = ["Bash(git:*)", "Bash(python3:*)"]
FILE_TOOLS = ["Read", "Edit", "Write", "Glob", "Grep"]
READ_TOOLS = ["Read", "Glob", "Grep"]
MESSAGING_ARMS = ("B1", "B1-roles")
API_KEY_ENV = "ANTHROPIC_API_KEY"
OAUTH_TOKEN_ENV = "CLAUDE_CODE_OAUTH_TOKEN"  # from `claude setup-token`; authenticates against a Claude subscription
BILLING_MODES = ("api", "subscription")


def billing_mode_for(api_set, oauth_set):
    """The billing constant for two booleans (an API key is set, the OAuth token is set): "api" wins when both are."""
    if api_set:
        return BILLING_MODES[0]
    if oauth_set:
        return BILLING_MODES[1]
    return None


def billing_mode(env):
    """How the claude driver would be billed from env (names only, values are never read out): "api" when an API key is set
    (it wins when both are), "subscription" when only the OAuth token is, else None."""
    return billing_mode_for(bool(env.get(API_KEY_ENV)), bool(env.get(OAUTH_TOKEN_ENV)))


def declared_billing(value):
    """The billing constant a declared value names (a lookup, so the result is one of the two constants), else None."""
    return {m: m for m in BILLING_MODES}.get(value) if isinstance(value, str) else None


def parse_claude_version(text):
    m = re.search(r"\d+\.\d+\.\d+(?:[-.][0-9A-Za-z.]+)?", text or "")
    return m.group(0) if m else None


class Driver:
    prompt_on_stdin = False  # True: the prompt is not in argv, the harness feeds it on the process's stdin (#1532)

    name = "driver"
    lists_logs = False
    passthrough = ()
    extra_env = {}

    def agent_env(self, base, scratch, agent=None):
        """The environment of an agent process: an allowlist taken from the harness environment, plus what the
        driver passes. The run's HOME, KLATCH_HOME and KLATCH_KEY_DIR are added by the harness, not here."""
        env = {k: base[k] for k in BASE_ENV_KEYS if k in base}
        for k in self.passthrough:
            if k in base:
                env[k] = base[k]
        env.update(self.extra_env_for(scratch))
        return env

    def extra_env_for(self, scratch):
        return {}

    def command(self, name, arm, prompt, cwd, out_dir, session=1, max_turns=None, role=None, model=None, max_usd=None,
                isolation=None):
        """session is 1, or 2 for the restart of an agent whose context was cleared (S9 resume); max_turns overrides the
        driver's turn cap for this one session (the first session of a resume run is cut by it). role is "integrator" or
        "supervisor" for a role member of K3 or B1-roles (#1421); model and max_usd override the driver's model and its
        per-agent budget for this one session (a role has its own). isolation is the dict of runisolation.iso_for (what this agent
        may name); the fake driver ignores it, the claude driver turns it into sandbox and permission settings (#1519)."""
        raise NotImplementedError

    def version(self):
        return None


class FakeDriver(Driver):
    name = "fake"
    lists_logs = True  # fake agents signal each other by listing the log directory, so it is not hidden from them (#1519)

    def __init__(self, script_path, klatch_bin=None, room="lobby"):
        self.script_path = script_path
        self.klatch_bin = klatch_bin
        self.room = room

    def command(self, name, arm, prompt, cwd, out_dir, session=1, max_turns=None, role=None, model=None, max_usd=None,
                isolation=None):
        argv = [sys.executable, os.path.join(HERE, "fake_agent.py"), "--script", self.script_path, "--name", name,
                "--arm", arm, "--out", out_dir, "--room", self.room, "--session", str(session)]
        if role:
            argv += ["--role", role]
        if self.klatch_bin:
            argv += ["--klatch-bin", self.klatch_bin]
        return argv, {}

    def version(self):
        return "fake"


class ClaudeDriver(Driver):
    name = "claude"
    prompt_on_stdin = True  # `ps -ww` shows every argument of every agent of the user; the prompt names the agent's paths (#1532)
    passthrough = (API_KEY_ENV, OAUTH_TOKEN_ENV)

    def agent_env(self, base, scratch, agent=None):
        """As the base class, but one credential only: with an API key set the token is not passed (the key is what bills)."""
        env = super().agent_env(base, scratch, agent)
        if billing_mode(base) == "api":
            env.pop(OAUTH_TOKEN_ENV, None)
        return env

    def __init__(self, claude_bin, model, max_turns, per_agent_usd, klatch_bin=None):
        self.claude_bin = claude_bin
        self.model = model
        self.max_turns = max_turns
        self.per_agent_usd = per_agent_usd
        self.klatch_bin = klatch_bin

    def extra_env_for(self, scratch):
        # the agent's tool state (its config directory) is per run, never the user's ~/.claude
        return {"CLAUDE_CONFIG_DIR": os.path.join(scratch, "claude-config")}

    def allowed_tools(self, arm, role=None):
        # a role member never edits the code (its prompt says so, and here it cannot): reading and the shell only
        tools = (READ_TOOLS if role else FILE_TOOLS) + GIT_TOOLS
        if arm.startswith("K") and self.klatch_bin:
            tools.append("Bash(%s:*)" % self.klatch_bin)
        if arm.startswith("B"):
            # waiting is a Bash call in a B arm (the K arms wait with `klatch wait`); no other shell is opened up
            tools.append("Bash(sleep:*)")
        if arm in MESSAGING_ARMS:
            tools += ["SendMessage", "ListAgents"]
        return tools

    def settings_for(self, arm, isolation=None):
        """The --settings JSON that decides native cross-session messaging (docs: cross-session-messaging.md). Only B1
        takes part: it accepts inbound messages unattended (a -p session cannot answer an approval dialog). Every other
        arm refuses inbound messages and has the two messaging tools removed, so nothing leaks between arms."""
        if arm in MESSAGING_ARMS:
            settings = {"crossSessionInbound": "accept"}
        else:
            settings = {"permissions": {"deny": ["SendMessage", "ListAgents"]}, "crossSessionInbound": "refuse"}
        extra = isolation_mod.sandbox_settings(isolation)
        if "permissions" in extra:  # the arm's own deny list stays; the isolation rules are added to it
            settings.setdefault("permissions", {})["deny"] = settings.get("permissions", {}).get("deny", []) + extra["permissions"]["deny"]
        if "sandbox" in extra:
            settings["sandbox"] = extra["sandbox"]
        return settings

    def settings_arg(self, name, arm, isolation, out_dir):
        """The value of --settings: the JSON itself, or (with the sandbox) the path of a file, because the JSON names the other
        agents' directories and an argument is visible to every process of the user (`ps -ww`, /proc). The file is staged at a
        numbered path in a staging directory (isolation["settings_path"], #1532), so the argument holds no agent token; the
        sandbox denies the agent that directory. A copy goes to the log directory."""
        settings = self.settings_for(arm, isolation)
        text = json.dumps(settings, sort_keys=True)
        if "sandbox" not in settings:
            return text
        path = isolation.get("settings_path") or os.path.join(isolation["settings_dir"], "settings.json")
        os.makedirs(os.path.dirname(path), exist_ok=True)
        for p in (path, os.path.join(out_dir, "%s.settings.json" % name)):
            with open(p, "w") as f:
                f.write(text + "\n")
        return path

    def command(self, name, arm, prompt, cwd, out_dir, session=1, max_turns=None, role=None, model=None, max_usd=None,
                isolation=None):
        argv = [self.claude_bin, "-p", "--model", model or self.model, "--setting-sources", "local",
                "--strict-mcp-config", "--disable-slash-commands", "--no-session-persistence",
                "--permission-mode", "acceptEdits", "--allowedTools"] + self.allowed_tools(arm, role) + [
                "--max-budget-usd", "%.2f" % (self.per_agent_usd if max_usd is None else max_usd), "--max-turns", str(max_turns or self.max_turns),
                "--output-format", "stream-json", "--verbose", "--include-hook-events",
                "--name", name, "--settings", self.settings_arg(name, arm, isolation, out_dir)]
        return argv, {}

    def version(self):
        import subprocess
        try:
            p = subprocess.run([self.claude_bin, "--version"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                               text=True, timeout=30)
        except (OSError, subprocess.SubprocessError):
            return None
        return parse_claude_version(p.stdout)
