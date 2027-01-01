"""Canaries of the metric instruments (#3073): each one is given a made-up run with the fault it counts and the same run
without it, and must report the first and not the second. runcli.canary_problem runs them with the checker and board canaries
(canary.py), so a run with a real driver records nothing from an instrument that cannot be seen to fail. No model.

CANARIES is {name: (instruments covered, canary)}; NOT_YET names the instruments runmetrics calls that have none."""
import json
import os
import shutil
import tempfile

import asks
import claimobs
import ctxcount
import runmetrics
import scale
import scenario
import shared
import storeexport
import streams
from runenv import git, minimal_env

KB = "klatch"


def _stream(command, result, final):
    state = streams.StreamState(KB)
    for e in ({"type": "assistant", "message": {"id": "m1", "content": [
                  {"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": command}}]}},
              {"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "content": result}]}},
              {"type": "result", "result": final, "num_turns": 1}):
        state.feed(json.dumps(e), t=1.0)
    return state


def _busy():
    return _stream(KB + " read lobby", "CONFLICT (content): Merge conflict in a.py", "I asked the user.")


def _quiet():
    return _stream("ls", "a.py", "done")


def _posting():
    return _stream(KB + " post lobby hi", "posted", "done")


def _wrong(**seen):
    """"ok", or the names of the checks that did not hold."""
    bad = [name for name, held in seen.items() if not held]
    return "ok" if not bad else "wrong: %s" % ", ".join(bad)


def _team():
    busy = runmetrics.team_metrics({"a": _busy().summary()})
    post = runmetrics.team_metrics({"a": _posting().summary()})
    none = runmetrics.team_metrics({"a": _quiet().summary()})
    return _wrong(conflict=busy["git_conflicts"] == 1, no_conflict=none["git_conflicts"] == 0,
                  message=post["messages"] == 1, no_message=none["messages"] == 0,
                  intervention=busy["human_interventions"] == 1, no_intervention=none["human_interventions"] == 0,
                  context=busy["coordination_context_tokens"] > 0, no_context=none["coordination_context_tokens"] == 0)


def _context():
    busy = ctxcount.context_record({"a": _busy().summary()})
    none = ctxcount.context_record({"a": _quiet().summary()})
    return _wrong(context=busy["chars"]["total"] > 0, no_context=none["chars"]["total"] == 0)


def _scale():
    busy = scale.stream_parts({"a": _busy()}, 1, 1)
    none = scale.stream_parts({"a": _quiet()}, 1, 0)
    return _wrong(read=busy["read_context_chars"] > 0, no_read=none["read_context_chars"] == 0)


def _asks():
    scn = {"slots": {}, "facts": {}}
    events = [{"agent": "a", "t": 1.0, "verb": "ask", "text": "seeking: the port"},
              {"agent": "b", "t": 3.0, "verb": "answer", "text": "answer: 80"}]
    asked = asks.compute(events, {}, scn, {}, {})
    none = asks.compute([], {}, scn, {}, {})
    return _wrong(ask=asked["asks_made"] == 1, no_ask=none["asks_made"] == 0)


def _recovery_time():
    slow = claimobs.recovery(5.0, [{"t": 2.0, "kind": "git_conflict"}])
    none = claimobs.recovery(5.0, [])
    return _wrong(time=slow["time_to_recover_s"] == 3.0, no_time=none["time_to_recover_s"] is None)


def _lost_edits():
    line = json.dumps({"type": "assistant", "message": {"id": "m1", "content": [
        {"type": "tool_use", "id": "t1", "name": "Edit", "input": {"file_path": "s.py", "new_string": "mine = 1"}}]}})
    lost = shared.lost_edit_events({"a": [line]}, "s.py", "", "other = 2\n")
    kept = shared.lost_edit_events({"a": [line]}, "s.py", "", "mine = 1\n")
    return _wrong(lost=len(lost) == 1, kept=not kept)


def _integration():
    scn = {"integration_checks": ["joined"]}
    return _wrong(failed=scenario.integration_ok(scn, [{"id": "joined", "pass": False}]) is False,
                  passed=scenario.integration_ok(scn, [{"id": "joined", "pass": True}]) is True)


def _store():
    def report(n):
        return {"claims": {"history": {"conflicts_handled": n, "refused": [{"name": "deadlock", "count": n}]}}}
    bad, none = storeexport.metrics(report(1)), storeexport.metrics(report(0))
    return _wrong(conflict=bad["claim_conflicts"] == 1, no_conflict=none["claim_conflicts"] == 0,
                  deadlock=storeexport.deadlock_refusals(report(1)) == 1,
                  no_deadlock=storeexport.deadlock_refusals(report(0)) == 0,
                  absent_is_not_zero=storeexport.metrics({})["claim_conflicts"] is None)


def _history_of(root, env, second_writes):
    """git_metrics of a repository where `a` writes its unit and a shared line, then `b` writes `second_writes`."""
    repo = tempfile.mkdtemp(dir=root)
    git(["init", "-q", "-b", "main"], repo, env)
    for author, files in (("bench", {"base.txt": "x\n"}), ("a", {"ua.py": "a = 1\n", "s.py": "from_a = 1\n"}),
                          ("b", second_writes)):
        for path, text in files.items():
            with open(os.path.join(repo, path), "w") as f:
                f.write(text)
        who = dict(env, GIT_AUTHOR_NAME=author, GIT_COMMITTER_NAME=author)
        git(["add", "-A"], repo, who)
        git(["commit", "-q", "-m", "canary"], repo, who)
    scn = {"units": {"ua": {"path": "ua.py"}, "ub": {"path": "ub.py"}},
           "agents": {"a": {"units": ["ua"]}, "b": {"units": ["ub"]}}, "shared_files": {"s.py": {"entry": "^from_"}}}
    return scenario.git_metrics(scn, repo, [], env)


def _git_history():
    root = tempfile.mkdtemp(prefix="cb-metric-canary-")
    try:
        env = minimal_env(os.environ, root)
        bad = _history_of(root, env, {"ua.py": "a = 2\n", "s.py": "from_b = 1\n"})
        none = _history_of(root, env, {"ub.py": "b = 1\n", "s.py": "from_a = 1\nfrom_b = 1\n"})
    finally:
        shutil.rmtree(root, ignore_errors=True)
    return _wrong(duplicate=bad["duplicate_work"] == 1, no_duplicate=none["duplicate_work"] == 0,
                  overwrite=bad["overwrites"] == 1, no_overwrite=none["overwrites"] == 0)


CANARIES = {
    "team": (("runmetrics.team_metrics",), _team),
    "context": (("ctxcount.context_record",), _context),
    "scale": (("scale.stream_parts",), _scale),
    "asks": (("asks.compute",), _asks),
    "recovery_time": (("claimobs.recovery",), _recovery_time),
    "lost_edits": (("shared.lost_edit_events",), _lost_edits),
    "integration": (("scenario.integration_ok",), _integration),
    "store": (("storeexport.metrics", "storeexport.deadlock_refusals"), _store),
    "git_history": (("scenario.git_metrics",), _git_history),
}

NOT_YET = ("asks.cross_check", "asks.from_streams", "chain.compute", "claimobs.policy", "history.analyze", "injmetrics.compute",
           "recovery.analyze", "recovery.git_recovery", "scenario.history_overwrites", "storeexport.path_metrics")


def run():
    """{name: "ok" or what the instrument got wrong}. A canary that cannot run is a canary that did not pass."""
    out = {}
    for name, (_instruments, canary) in CANARIES.items():
        try:
            out[name] = canary()
        except Exception as e:
            out[name] = "could not run: %s" % str(e)[:300]
    return out
