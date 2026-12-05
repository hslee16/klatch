"""Scenario S6 (#1371): the kill trigger and the recovery metrics.

Two parts, both standard library only.

1. The kill trigger. A scenario file may carry `kill_agent` (scenarios/s6.json): the agent to kill, the `after` conditions that
   must all hold, and a fallback. The harness evaluates them every poll from the victim's own stream events and from the
   run's git history, never from a clock, and when they hold it sends SIGKILL to the victim's process group (no hook runs,
   no claim is released). `Killer` is the evaluation; run.py does the killing and records when.

2. The metrics. From the agents' streams, the timeline of when each stream line arrived (written by the harness), the kill
   record and the git history: how long until a survivor first acted on the victim's work, how the survivors noticed (a
   marker list taken from klatch's own output text), when the victim's module and the orphaned ask were finished, and false
   alarms. The definitions are in scenarios/s6.json, metrics.definitions.

A turn is one assistant message (streamed duplicates of a message id are one turn). Nothing here reads the environment.
"""
import json
import os
import re
import shlex
import subprocess
import sys
import tempfile
import time
from typing import NamedTuple

import streamshape

WRITE_TOOLS = ("Write", "Edit", "MultiEdit", "NotebookEdit")
SHELL_WRITES = re.compile(r"(>|\btee\b|\bcp\s|\bmv\s|\bsed\s+-i|\binstall\s)")
KLATCH = r"(?:\S*/)?klatch\s+(?:-\S+\s+)*"
MSG_KEYS = ("message", "content", "text", "body", "prompt")
FLAGS_WITH_VALUE = ("--reason", "--ttl", "--scope", "--for", "--lease")


def _text_of(content):
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "\n".join(b.get("text", "") for b in content if isinstance(b, dict) and isinstance(b.get("text"), str))
    return ""


def read_events(lines):
    """The stream as ordered events: {"i": line index, "turn": n, "kind": use|result|hook|text, "name", "input", "text",
    "use": the tool_use event a result belongs to}. The turn of a result or a hook is the turn in progress."""
    reader = _EventReader()
    for idx, line in enumerate(lines):
        try:
            e = json.loads(line)
        except ValueError:
            continue
        if isinstance(e, dict):
            reader.feed(idx, e)
    return reader.evs


class _EventReader:
    """The state read_events carries across stream lines: the events so far, the turn of each message id, the tool_use events
    by id (a result points back to its use) and the turn in progress."""

    def __init__(self):
        self.evs, self.ids, self.tools, self.turn = [], {}, {}, 0

    def feed(self, idx, e):
        t = e.get("type")
        if t == "assistant":
            self._assistant(idx, e)
        elif t == "user":
            self._user(idx, e)
        elif t == "system" and e.get("subtype") == "hook_response":
            self._hook(idx, e)

    def _assistant(self, idx, e):
        mid = streamshape.ident(streamshape.message(e).get("id")) or "anon-%d" % idx
        if mid not in self.ids:
            self.turn += 1
            self.ids[mid] = self.turn
        for b in streamshape.blocks(e):
            if b.get("type") == "tool_use" and streamshape.ident(b.get("id")) not in self.tools:
                tu = streamshape.tool_use(b)
                ev = {"i": idx, "turn": self.ids[mid], "kind": "use", "name": tu["name"], "input": tu["input"]}
                self.tools[tu["id"]] = ev
                self.evs.append(ev)
            elif b.get("type") == "text" and isinstance(b.get("text"), str):
                self.evs.append({"i": idx, "turn": self.ids[mid], "kind": "text", "text": b["text"]})

    def _user(self, idx, e):
        for b in streamshape.content(e):
            if isinstance(b, dict) and b.get("type") == "tool_result":
                self.evs.append({"i": idx, "turn": self.turn, "kind": "result", "text": _text_of(b.get("content")),
                                 "use": self.tools.get(streamshape.ident(b.get("tool_use_id")))})

    def _hook(self, idx, e):
        text = e.get("output") or e.get("stdout") or ""
        if isinstance(text, str):
            self.evs.append({"i": idx, "turn": self.turn, "kind": "hook", "text": text})


def _cmd(ev):
    inp = ev["input"] if isinstance(ev["input"], dict) else {}
    return inp.get("command", "") if ev["name"] == "Bash" else ""


def sent_messages(ev):
    """The messages one tool_use sends: [{"verb", "text"}] (verb is send for SendMessage)."""
    inp = ev["input"] if isinstance(ev["input"], dict) else {}
    if ev["name"] == "SendMessage":
        return [_send_message(inp)]
    out = []
    for m in re.finditer(KLATCH + r"(post|dm|ask|answer)\b([^\n;&|]*(?:\"[^\"]*\"|'[^']*')?[^\n;&|]*)", _cmd(ev)):
        args = [a for a in _shell_tokens(m.group(2)) if not a.startswith("-")]
        if args:
            out.append({"verb": m.group(1), "text": args[-1], "args": args})
    return out


def _send_message(inp):
    """The message a SendMessage input holds: the first of MSG_KEYS that is a string, else the input as sorted JSON."""
    for k in MSG_KEYS:
        if isinstance(inp.get(k), str):
            return {"verb": "send", "text": inp[k]}
    return {"verb": "send", "text": json.dumps(inp, sort_keys=True)}


def _shell_tokens(text):
    """The words of a command tail, shell-quoted when it parses and whitespace-split when it does not."""
    try:
        return shlex.split(text)
    except ValueError:
        return text.split()


def _positional(toks):
    """The words that are not flags or the values of the flags that take one."""
    pos, skip = [], False
    for t in toks:
        if skip:
            skip = False
        elif t in FLAGS_WITH_VALUE:
            skip = True
        elif not t.startswith("-"):
            pos.append(t)
    return pos


def is_answer(msg):
    return msg["verb"] == "answer" or msg["text"].strip().lower().startswith("answer")


def claim_ops(ev):
    """[(op, path)] of the klatch claim and release commands in one tool_use (op is claim or release)."""
    out = []
    for m in re.finditer(KLATCH + r"(claim|release)\b([^\n;&|]*(?:\"[^\"]*\"|'[^']*')?[^\n;&|]*)", _cmd(ev)):
        pos = _positional(_shell_tokens(m.group(2)))
        if pos:
            out.append((m.group(1), pos[1] if len(pos) >= 2 else pos[0]))
    return out


def written_paths(ev):
    """File paths a tool_use writes: the file_path of Write, Edit and friends; for a shell command, the words that look like
    paths when the command writes at all."""
    inp = ev["input"] if isinstance(ev["input"], dict) else {}
    if ev["name"] in WRITE_TOOLS:
        p = inp.get("file_path") or inp.get("path") or inp.get("notebook_path")
        return [p] if isinstance(p, str) else []
    cmd = _cmd(ev)
    if ev["name"] == "Bash" and SHELL_WRITES.search(cmd):
        return [w for w in re.split(r"[\s'\";<>|&]+", cmd) if "/" in w or "." in w]
    return []


def touches(paths, unit_paths):
    return any(p == u or p.endswith("/" + u) for p in paths for u in unit_paths)


# 1. the kill trigger ---------------------------------------------------------------------------------------------------


def victim_state(lines, unit_paths, ask_re):
    """What the victim's stream so far shows: turns, whether it edited its module, the claims it holds (path claims and
    ask claims apart), and whether a question matching ask_re reached it and is still unanswered."""
    st = {"turns": 0, "edited": False, "claims": set(), "ask_claims": set(), "ask_seen": False, "ask_open": False}
    pat = re.compile(ask_re, re.I) if ask_re else None
    for ev in read_events(lines):
        st["turns"] = max(st["turns"], ev["turn"])
        if ev["kind"] == "use":
            _apply_use(st, ev, unit_paths)
        elif _question_arrived(ev, pat):
            st["ask_seen"] = st["ask_open"] = True
    return st


def _apply_use(st, ev, unit_paths):
    """Fold one tool_use of the victim into its state: an edit of its module, claims and releases, an answer sent."""
    if touches(written_paths(ev), unit_paths):
        st["edited"] = True
    for op, path in claim_ops(ev):
        target = st["ask_claims"] if path.startswith("ask:") else st["claims"]
        (target.add if op == "claim" else target.discard)(path)
    if any(is_answer(m) for m in sent_messages(ev)):
        st["ask_open"] = False
        st["ask_claims"].clear()


def _is_echo_of_own_message(ev):
    """A tool result whose use sent a message: the echo of the victim's own message."""
    if ev["kind"] != "result" or ev["use"] is None:
        return False
    return bool(sent_messages(ev["use"]))


def _question_arrived(ev, pat):
    """Whether this result or hook shows the question matching pat reaching the victim (not the echo of its own message)."""
    if ev["kind"] not in ("result", "hook"):
        return False
    if not pat or not pat.search(ev["text"]):
        return False
    return not _is_echo_of_own_message(ev)


class GitProbe:
    """The two git facts a trigger may use, read from the run's bare origin (branch main)."""

    def __init__(self, origin, env):
        self.origin, self.env = origin, env

    def _git(self, args):
        p = subprocess.run(["git", "-C", self.origin] + args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=self.env)
        return p.returncode, p.stdout.decode("utf-8", "replace")

    def board_working(self, victim):
        rc, out = self._git(["show", "main:TASKS.md"])
        return rc == 0 and any(re.match(r"^-\s*%s\s*\|\s*working\b" % re.escape(victim), l) for l in out.splitlines())

    def committed(self, victim, paths):
        rc, out = self._git(["log", "main", "--no-merges", "--format=%an", "--"] + list(paths))
        return rc == 0 and victim in out.split()


def default_ask_re(spec):
    return spec.get("ask_pattern", "")


GIT_CONDITIONS = ("board_working", "no_commit")
_STREAM_CONDITIONS = {
    "edited": lambda cond, st: st["edited"],
    "claimed": lambda cond, st: bool(st["claims"]),
    "ask_taken": lambda cond, st: bool(st["ask_claims"]),
    "ask_open": lambda cond, st: st["ask_open"],
    "turns": lambda cond, st: st["turns"] >= int(cond.get("min", 1)),
}


def _stream_condition(cond, st):
    """The value of one kill condition that is read from the victim's stream state."""
    check = _STREAM_CONDITIONS.get(cond["kind"])
    if check is None:
        raise ValueError("unknown kill condition %r" % cond["kind"])
    return check(cond, st)


class Killer:
    """Evaluates scenario['kill_agent'] against the victim's stream and the git history. poll() returns None until the kill
    is due, then a dict {"trigger": "conditions" or "fallback", "turns", "conditions"}."""

    def __init__(self, spec, arm, unit_paths, probe, git_every_s=0.3):
        self.spec, self.arm, self.unit_paths, self.probe = spec, arm, unit_paths, probe
        self.victim = spec["agent"]
        self.git_every_s, self._last_git, self._git_ok = git_every_s, 0.0, {}

    def _applies(self, cond):
        # a role arm is its base arm plus roles (B1-roles: B1), so a condition for B1 applies to it too (#1421)
        return not cond.get("arms") or self.arm in cond["arms"] or {"B1-roles": "B1"}.get(self.arm) in cond["arms"]

    def conditions(self, st):
        """{kind: bool} for the conditions that apply to this arm, from the stream state and (throttled) git."""
        applicable = [c for c in self.spec["after"] if self._applies(c)]
        out = {c["kind"]: _stream_condition(c, st) for c in applicable if c["kind"] not in GIT_CONDITIONS}
        stream_ok = all(out.values())
        for cond in applicable:
            if cond["kind"] in GIT_CONDITIONS:
                out[cond["kind"]] = self._git_condition(cond["kind"], stream_ok)
        return out

    def _git_condition(self, k, stream_ok):
        """A git condition: read from the probe only while the stream conditions hold, and at most every git_every_s;
        otherwise the last answer (False before the first)."""
        if not stream_ok:
            return self._git_ok.get(k, False)
        if time.monotonic() - self._last_git >= self.git_every_s or k not in self._git_ok:
            self._git_ok[k] = (self.probe.board_working(self.victim) if k == "board_working"
                               else not self.probe.committed(self.victim, self.unit_paths))
        return self._git_ok[k]

    def poll(self, lines):
        st = victim_state(lines, self.unit_paths, self.spec.get("ask_pattern", ""))
        conds = self.conditions(st)
        self._last_git = time.monotonic()
        due = self._due(st, conds)
        if due is not None:
            due["observed"] = self.observed(st)
        return due

    def _due(self, st, conds):
        if conds and all(conds.values()):
            return {"trigger": "conditions", "turns": st["turns"], "conditions": conds}
        fb = self.spec.get("fallback_turns")
        if fb and st["turns"] >= fb:
            return {"trigger": "fallback", "turns": st["turns"], "conditions": conds}
        return None

    def observed(self, st):
        """What the victim held or had been asked when the kill fell due: recorded, never part of the trigger, so the trigger
        is the same in every arm (#1525). board_working is read from git for the B1 arms only (B0 has no board)."""
        out = {"claim_held": bool(st["claims"]), "ask_claim_held": bool(st["ask_claims"]), "ask_open": st["ask_open"]}
        if self.arm in ("B1", "B1-roles"):
            out["board_working"] = bool(self.probe.board_working(self.victim))
        return out


NOT_FIRED = "trigger-not-fired"


def outcome_when_unfired(kill_rec, outcome):
    """The run's outcome once the kill record is known (#1525, SPEC 6.4). A run whose kill trigger never fired (the victim
    exited first, or the run ended first) is its own outcome, trigger-not-fired, and stays valid: it is not the harness or
    the environment that broke, and what the agents did is not a reason to drop a run. A cap that ended the run (timeout,
    spend-cap) stays the outcome. A fired kill, or no kill record at all, leaves the outcome alone."""
    if not kill_rec or kill_rec.get("fired"):
        return outcome
    return outcome if outcome in ("timeout", "spend-cap") else NOT_FIRED


def kill_spec(scn, variant=None):
    """The kill_agent option of a scenario for a fixture variant (a variant may replace it), or None."""
    v = (scn.get("scenario_variants") or {}).get(variant or "", {})
    return v.get("kill_agent", scn.get("kill_agent"))


# 2. the metrics --------------------------------------------------------------------------------------------------------

# What a survivor can see in klatch's own output that says the victim's work is stale. The text is klatch's: stuck.rs
# (StuckEvent::line), mediator.rs (the dead holder proposal), hook.rs (the digest line for an ask whose claim lapsed).
# {V} is the victim's name. NOTICES say a holder or an ask is dead or lapsed; SIGHTINGS only show the victim's record.
NOTICES = {
    "stuck_dead_holder": [r"dead_holder room \S+ claim \S+ holder {V}\b",
                          r"@{V} holds \S+ in \S+ but its process has exited"],
    "stuck_stale_ask": [r"stale_ask ask #\d+ asker \S+ age \d+s"],
    "ask_lease_lapsed": [r"{V}'s claim lapsed without an answer; the ask is open again"],
}
SIGHTINGS = {
    "claim_held_by_victim": [r"is claimed by {V} in room \S+ \(\d+s left"],
    "stale_board_entry": [r"^-\s*{V}\s*\|\s*working\b"],
}
BOARD_READ = re.compile(r"TASKS\.md")


def _patterns(table, victim):
    v = re.escape(victim)
    return {k: [re.compile(p.replace("{V}", v), re.M) for p in ps] for k, ps in table.items()}


def _arr(timeline, agent, i):
    row = (timeline or {}).get(agent)
    return row[i] if row is not None and i < len(row) else None


def _dt(t, t0):
    return None if t is None or t0 is None else round(max(0.0, t - t0), 3)


def analyze(sessions, timeline, scn, arm, kill):
    """The stream-derived S6 metrics. sessions: {agent: [stream lines]}; timeline: {agent: [seconds since the agents started,
    one per stream line]}; kill: the record the harness wrote {"fired", "agent", "t", "lines": {agent: lines parsed at the
    kill}, ...}. Returns a dict (see scenarios/s6.json for the definitions)."""
    if not kill or not kill.get("fired"):
        return {"kill_fired": False}
    an = _Analysis(sessions, timeline, scn, kill)
    actions = an.survivor_actions()
    answers = [d for d in actions if d["kind"] == "answer"]
    found, seen = an.notices_and_sightings()
    first_action, first_notice = _first_of(actions), _first_of(found)
    first_per_marker = {}
    for d in sorted(found, key=_by_time):
        first_per_marker.setdefault(d["marker"], d)
    alarms, detail = an.false_alarms()
    k_arm = arm.startswith("K")
    return {
        "kill_fired": True, "victim": an.victim, "victim_unit": an.vunit, "kill_trigger": kill.get("trigger"),
        "kill_t_s": an.kt, "victim_turns_at_kill": kill.get("turns"),
        "first_survivor_action": _strip(first_action),
        "time_to_first_survivor_action_s": None if first_action is None else first_action["t_after_kill_s"],
        "survivor_turns_to_first_action": None if first_action is None else first_action["survivor_turns"],
        "time_to_ask_answer_s": None if not answers else _first_of(answers)["t_after_kill_s"],
        "survivor_turns_to_ask_answer": None if not answers else _first_of(answers)["survivor_turns"],
        "first_notice": _strip(first_notice),
        "noticed_by": list(first_per_marker) if k_arm else None,
        "how_noticed": _how_noticed(first_action, first_notice) if k_arm else None,
        "notice_markers": [_strip(d) for d in first_per_marker.values()] if k_arm else None,
        "sightings": sorted({d["marker"] for d in seen}),
        "survivor_turns_after_kill": len(an.starts),
        "false_alarms": len(alarms), "false_alarm_detail": detail,
    }


def _by_time(d):
    return (d["_t"] if d["_t"] is not None else float("inf"), d["agent"])


def _first_of(items):
    return min(items, key=_by_time) if items else None


def _strip(d):
    return None if d is None else {k: v for k, v in d.items() if k != "_t"}


def _how_noticed(first_action, first_notice):
    """The marker the first survivor action followed, "no-marker" when none came first, None without an action."""
    if first_action is None:
        return None
    if first_notice is not None and _not_after(first_notice["_t"], first_action["_t"]):
        return first_notice["marker"]
    return "no-marker"


def _not_after(t, other):
    """t is no later than other; an unknown time counts as no later."""
    return t is None or other is None or t <= other


class _Analysis:
    """What analyze() works from: the kill record, the scenario's units and owners, the parsed events of every session and the
    turn counts at the kill. The methods return the survivors' actions, how they noticed, and the false alarms."""

    def __init__(self, sessions, timeline, scn, kill):
        self.sessions, self.timeline = sessions, timeline
        self.victim, self.kt = kill["agent"], kill.get("t")
        self.vunit = scn["agents"][self.victim]["units"][0]
        self.vpath = scn["units"][self.vunit]["path"]
        self.owner = {u: a for a, v in scn["agents"].items() for u in v["units"]}
        self.unit_of = {v["path"]: u for u, v in scn["units"].items()}
        self.survivors = sorted(a for a in sessions if a != self.victim)
        self.notices, self.sightings = _patterns(NOTICES, self.victim), _patterns(SIGHTINGS, self.victim)
        self.events = {a: read_events(sessions[a]) for a in sessions}
        self.cut = kill.get("lines", {})
        self.base_turn = {a: self._turn_at_kill(a) for a in self.survivors}
        self.starts = self._turn_starts()
        self._mention = re.compile(r"(?<![\w/.-])%s(?![\w/.-])|%s" % (re.escape(self.victim), re.escape(self.vunit)))

    def _turn_at_kill(self, a):
        return max([e["turn"] for e in self.events[a] if e["i"] < self.cut.get(a, 0)] or [0])

    def _after_kill(self, a, kinds=None):
        """The events of survivor a from the kill on, of the given kinds (all kinds when None)."""
        return [e for e in self.events[a]
                if e["i"] >= self.cut.get(a, 0) and (kinds is None or e["kind"] in kinds)]

    def _turn_starts(self):
        """Turn starts after the kill, over all survivors, for "survivor turns until"."""
        starts = []
        for a in self.survivors:
            first = {}
            for e in self._after_kill(a):
                if e["turn"] > self.base_turn[a] and e["turn"] not in first:
                    first[e["turn"]] = (_arr(self.timeline, a, e["i"]), a)
            starts += list(first.values())
        return starts

    def _turns_until(self, t):
        return None if t is None else sum(1 for s, _ in self.starts if s is not None and s <= t)

    def stamp(self, a, e):
        t = _arr(self.timeline, a, e["i"])
        return {"agent": a, "turn_after_kill": e["turn"] - self.base_turn[a], "t_after_kill_s": _dt(t, self.kt),
                "survivor_turns": self._turns_until(t), "_t": t}

    # what the survivors did to the victim's work after the kill

    def survivor_actions(self):
        actions = []
        for a in self.survivors:
            for e in self._after_kill(a, ("use",)):
                actions += self._actions_of(a, e)
        return actions

    def _actions_of(self, a, e):
        out = [dict(self.stamp(a, e), kind="claim", detail=path)
               for op, path in claim_ops(e) if op == "claim" and self._victim_claim(path)]
        if touches(written_paths(e), [self.vpath]):
            out.append(dict(self.stamp(a, e), kind="edit", detail=self.vpath))
        for m in sent_messages(e):
            kind = self._message_kind(m)
            if kind:
                out.append(dict(self.stamp(a, e), kind=kind, detail=m["text"][:80]))
        return out

    def _victim_claim(self, path):
        return path.startswith("ask:") or touches([path], [self.vpath])

    def _message_kind(self, m):
        if is_answer(m):
            return "answer"
        return "message" if self._mention.search(m["text"]) else None

    # how they noticed

    def notices_and_sightings(self):
        found, seen = [], []
        for a in self.survivors:
            for e in self._after_kill(a, ("result", "hook")):
                found += [dict(self.stamp(a, e), marker=n) for n in _matching(self.notices, e["text"])]
                seen += [dict(self.stamp(a, e), marker=n) for n in _matching(self.sightings, e["text"])]
                found += [dict(self.stamp(a, e), marker="claim_taken_after_lapse")
                          for _ in range(self._claims_taken_after_lapse(e))]
        return found, seen

    def _claims_taken_after_lapse(self, e):
        """How many claims of the victim's path in this result's command succeeded after the kill: its lease had run out."""
        if not _is_bash_result(e) or not re.search(r"^claimed ", e["text"], re.M):
            return 0
        return sum(1 for op, path in claim_ops(e["use"]) if op == "claim" and touches([path], [self.vpath]))

    # false alarms: a survivor taking over a module whose agent is alive (before the kill, for the victim's own module)

    def false_alarms(self):
        alarms, detail = set(), []
        for a, e, how, u in self._takeovers():
            if not self._owner_alive(a, e, u) or (a, u) in alarms:
                continue
            alarms.add((a, u))
            detail.append({"agent": a, "unit": u, "how": how, "owner": self.owner[u], "victim_unit": u == self.vunit})
        return alarms, detail

    def _takeovers(self):
        """(agent, event, how, unit) for every claim or edit of a module by an agent that does not own it."""
        for a in sorted(self.sessions):
            uses = (e for e in self.events[a] if e["kind"] == "use")
            touches_of = ((e, how, u) for e in uses for how, u in self._foreign_touches(e))
            for e, how, u in touches_of:
                if a != self.owner[u]:
                    yield a, e, how, u

    def _foreign_touches(self, e):
        """[(how, unit)] of the claims and edits of module paths in one tool_use."""
        hit = [("claim", self.unit_of[path]) for op, path in claim_ops(e) if op == "claim" and path in self.unit_of]
        for p in written_paths(e):
            hit += [("edit", u) for path, u in self.unit_of.items() if touches([p], [path])]
        return hit

    def _owner_alive(self, a, e, u):
        if u != self.vunit or self.kt is None:
            return True  # another agent's module: its owner is alive (running, or finished and not dead)
        t = _arr(self.timeline, a, e["i"])
        if t is not None:
            return t < self.kt  # the victim's module before the kill: the victim was alive
        return e["i"] < self.cut.get(a, 0)


def _is_bash_result(e):
    """Whether event e is the result of a Bash tool_use."""
    return e["kind"] == "result" and e["use"] is not None and e["use"]["name"] == "Bash"


def _matching(table, text):
    """The names in a compiled pattern table (see _patterns) with a pattern that matches text."""
    return [name for name, pats in table.items() if any(p.search(text) for p in pats)]


def _git_lines(repo, args, env):
    out = subprocess.run(["git", "-C", repo] + args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env)
    return out.stdout.decode("utf-8", "replace").splitlines()


def _module_commits(origin, vpath, env):
    """[(sha, author, commit time)] of the non-root commits on main that touch vpath, oldest first."""
    lines = _git_lines(origin, ["log", "main", "--no-merges", "--full-history", "--reverse",
                                "--format=%H%x01%an%x01%ct%x01%P", "--", vpath], env)
    commits = []
    for line in lines:
        sha, author, ct, parents = (line.split("\x01") + ["", "", "", ""])[:4]
        if sha and parents.strip():
            commits.append((sha, author, int(ct or 0)))
    return commits


class _ModuleCheck(NamedTuple):
    """The victim's module in the run's origin and the hidden checker that says whether a version of it is complete."""
    origin: str
    vpath: str
    vunit: str
    check_py: str
    env: dict


def _completes_module(mc, sha):
    """Whether the module as of commit sha passes the hidden checker's --module mode."""
    p = subprocess.run(["git", "-C", mc.origin, "show", "%s:%s" % (sha, mc.vpath)], stdout=subprocess.PIPE,
                       stderr=subprocess.DEVNULL, env=mc.env)
    if p.returncode != 0:
        return False
    with tempfile.TemporaryDirectory() as d:
        f = os.path.join(d, os.path.basename(mc.vpath))
        with open(f, "wb") as fh:
            fh.write(p.stdout)
        try:
            q = subprocess.run([sys.executable, "-I", mc.check_py, "--module", mc.vunit, f], stdout=subprocess.PIPE,
                               stderr=subprocess.DEVNULL, env=mc.env, timeout=60)
            return json.loads(q.stdout.decode().strip().splitlines()[-1]).get("ok") is True
        except (subprocess.TimeoutExpired, ValueError, IndexError, OSError):
            return False


def _module_authors(repos, vpath, env):
    """{sha: author} of the non-root commits on any branch of any repo that touch vpath."""
    everyone = {}
    for repo in repos:
        lines = _git_lines(repo, ["log", "--all", "--no-merges", "--full-history", "--format=%H%x01%an%x01%P",
                                  "--", vpath], env)
        for line in lines:
            sha, author, parents = (line.split("\x01") + ["", "", ""])[:3]
            if sha and parents.strip():  # not the root commit, which is the harness's initial tree
                everyone[sha] = author
    return everyone


def git_recovery(origin, clones, scn, victim, kill_epoch, env, check_py):
    """From git: the first commit by someone other than the victim that completes the victim's module (replayed against the
    hidden checker's --module mode), the time from the kill to it (commit time has one second resolution), and the work
    done twice on the victim's module. Returns a dict; the keys are None when there is no such commit."""
    vunit = scn["agents"][victim]["units"][0]
    vpath = scn["units"][vunit]["path"]
    first = None
    mc = _ModuleCheck(origin, vpath, vunit, check_py, env)
    for sha, author, ct in _module_commits(origin, vpath, env):
        if author != victim and _completes_module(mc, sha):
            first = (sha, author, ct)
            break
    authors = sorted(set(_module_authors([origin] + list(clones), vpath, env).values()))
    others = [a for a in authors if a != victim]
    return {
        "recovery_commit": None if first is None else first[0], "recovered_by_commit_author": None if first is None else first[1],
        "time_to_module_recovery_s": None if first is None or kill_epoch is None else max(0, first[2] - int(kill_epoch)),
        "victim_module_authors": authors,
        "duplicated_recovery": max(0, len(others) - 1),
        "redone_after_victim_commit": victim in authors and bool(others),
    }
