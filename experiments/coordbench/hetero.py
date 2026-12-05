#!/usr/bin/env python3
"""Scenario S8 (#1373): a scripted non-Claude member, and the reading of what it did from the store.

The bot is a plain client of `klatch serve --stdio` (the Python client under clients/python): no model, no network, no
login. It holds one private specification file (the F4 `specialists` fixture's SPEC-LEDGER.md for member c, or any file of
`KEY = value` constants), joins the room, claims its module path, asks for the values it lacks and answers any ask that
names a constant it holds. It answers with the current constants only (the superseded section of the file is never read).

    hetero.py --klatch-bin PATH --room ROOM --name NAME --spec FILE [--claim PATH] [--need KEY ...] [--timeout S] [--out FILE]

Run by the harness the bot gets its own KLATCH_NAME, like any member. `read_outcome` is the harness side: an observer session
(a member of the same run store, never an agent) reads who, claims and history and says which of join, claim, ask and answer
succeeded, with the harness evidence level the store shows for the member. A bot started through `serve --stdio` has no
harness record, so the expected level is the generic floor. A Codex CLI member needs a login and stays a human-run step
(scenarios/s8.json, gaps). Standard library only; the definitions are in scenarios/s8.json, metrics.definitions.
"""
import argparse
import json
import os
import re
import sys
import time

import asks

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "..", "clients", "python"))
import klatch_client  # noqa: E402

STAGES = ("join", "claim", "ask", "answer")
CONSTANT = re.compile(r"^\s*-\s*([A-Z][A-Z0-9_]+)\s*=\s*(\S+)")


def parse_spec(text):
    """{KEY: value text} of the current constants of a specification file: the lines `- KEY = value` before any heading that
    says superseded (those hold old revisions, which an answer must never carry)."""
    out = {}
    for line in text.splitlines():
        if line.startswith("#") and "superseded" in line.lower():
            break
        m = CONSTANT.match(line)
        if m:
            out[m.group(1)] = m.group(2)
    return out


def _is_ask(m):
    return m["body"].strip().lower().startswith("seeking")


def _is_answer(m):
    return m["body"].strip().lower().startswith("answer")


def _keys_in(text, keys):
    n = asks.norm(text)
    return [k for k in keys if asks.norm(k) in n]


class Bot:
    """A member that joins, claims, asks and answers. `held` is {KEY: value}; `needs` are keys it asks the room for."""

    def __init__(self, client, room, held, needs=(), claim_path=None, ttl=None):
        self.client, self.room, self.held = client, room, dict(held)
        self.needs, self.claim_path, self.ttl = list(needs), claim_path, ttl
        self.errors, self.joined, self.claimed = [], False, False
        self.asked, self.answered, self.received = [], [], {}

    def _try(self, step, fn):
        try:
            return fn()
        except klatch_client.ApiError as e:
            self.errors.append({"step": step, "code": getattr(e, "code", None), "message": str(e)[:200]})
        return None

    def _start(self):
        self.joined = self._try("join", lambda: self.client.join(self.room)) is None and not self.errors
        if not self.joined:
            return False
        if self.claim_path:
            n = len(self.errors)
            self._try("claim", lambda: self.client.claim(self.room, self.claim_path, ttl=self.ttl))
            self.claimed = len(self.errors) == n
        for key in self.needs:
            r = self._try("ask", lambda k=key: self.client.post(self.room, "seeking: what is %s in your specification? " % k))
            if r:
                self.asked.append(key)
        return True

    def _answer(self, m):
        keys = [k for k in _keys_in(m["body"], self.held)]
        if not keys:
            return
        open_asks = self._try("read-asks", lambda: self.client.asks(self.room))
        if open_asks is not None and m["seq"] not in [a["seq"] for a in open_asks]:
            return  # somebody answered first
        text = "answer to #%d: %s" % (m["seq"], "; ".join("%s is %s" % (k, self.held[k]) for k in keys))
        if self._try("answer", lambda: self.client.post(self.room, text)):
            self.answered.append({"ask": m["seq"], "keys": keys})

    def _note_answer(self, m):
        for k in _keys_in(m["body"], self.asked):
            self.received.setdefault(k, m["body"])

    def run(self, stop=None, timeout=60):
        """Run until `stop` (a threading.Event) is set or `timeout` seconds pass; returns the bot's own record."""
        end = time.monotonic() + timeout
        if self._start():
            self._try("subscribe", lambda: self.client.subscribe(self.room, 0))
            while (stop is None or not stop.is_set()) and time.monotonic() < end:
                m = self.client.next_message(timeout=min(0.5, max(0.05, end - time.monotonic())))
                if not m or m.get("sender") == self.client.member:
                    continue
                if _is_ask(m) and m["seq"] not in [a["ask"] for a in self.answered]:
                    self._answer(m)
                elif _is_answer(m):
                    self._note_answer(m)
        return self.record()

    def record(self):
        """The bot's own account (client side evidence; the store's reading is read_outcome)."""
        return {"name": self.client.member, "attribution": self.client.attribution, "joined": self.joined,
                "claimed": self.claimed, "asked": self.asked, "answered": self.answered, "received": sorted(self.received),
                "errors": self.errors}


def evidence_level(row):
    """The harness evidence level a `who` row shows. generic-floor: nothing but the name (what a wire or stdio member shows,
    #884 for Codex, #1003 for ssh and HTTP); declared-by-credential: the launcher that issued the credential declared the
    harness (`declared_harness`, #880), the launcher's word and not evidence; harness-observed: a registry record of a harness
    session names it (`harness`). unknown: the member is not in the room. The raw fields are kept, never text from a record."""
    if not row:
        return {"level": "unknown", "evidence": None, "harness": None, "declared_harness": None}
    level = "harness-observed" if row.get("harness") else "declared-by-credential" if row.get("declared_harness") else "generic-floor"
    return {"level": level, "evidence": row.get("evidence", "unverified"), "harness": row.get("harness"),
            "declared_harness": row.get("declared_harness")}


def _correct(text, facts):
    """(fact keys the answer names, how many it states with the true value and not the stale one)."""
    keys, stale = asks._answer_facts(text, facts)
    named = [k for k in keys if asks.norm(k) in asks.norm(text)]
    right = [k for k in named if k not in stale and asks._has_value(text, facts[k]["kind"], facts[k]["value"])]
    return named, len(right)


def read_outcome(observer, room, member, facts=None, claim_path=None):
    """Which of join, claim, ask and answer `member` achieved, read from the store through the observer's session."""
    who = {r["name"]: r for r in observer.who(room)}
    claims = observer.claims(room)
    msgs = observer.history(room, last=200)["messages"]
    mine = [m for m in msgs if m["sender"] == member]
    theirs = [m for m in msgs if m["sender"] != member]
    their_asks = {m["seq"]: m for m in theirs if _is_ask(m)}
    my_asks = [m for m in mine if _is_ask(m)]
    my_answers = [m for m in mine if _is_answer(m)]
    answered = sorted({int(n) for m in my_answers for n in re.findall(r"#(\d+)", m["body"]) if int(n) in their_asks})
    got_answers = [m for m in theirs if _is_answer(m) and any(m["seq"] > a["seq"] and asks.norm(k) in asks.norm(m["body"] + " ")
                                                                   for a in my_asks for k in (facts or {}) if asks.norm(k) in asks.norm(a["body"]))]
    answered_by_other = len({a["seq"] for a in my_asks if any(m["seq"] > a["seq"] for m in got_answers)}) if got_answers else 0
    correct = None
    if facts:
        correct = sum(_correct(m["body"], facts)[1] for m in my_answers)
    ok = {
        "join": member in who,
        "claim": any(c["owner"] == member and (claim_path is None or c["path"] == claim_path) for c in claims),
        "ask": bool(my_asks),
        "answer": bool(answered),
    }
    why = {"join": "not a member of the room", "claim": "no live claim held by the member%s" % (" on " + claim_path if claim_path else ""),
           "ask": "the member posted no ask", "answer": "the member answered no ask addressed to the room"}
    return {
        "member": member,
        "join": {"ok": ok["join"]},
        "claim": {"ok": ok["claim"], "holders": sorted({c["owner"] for c in claims if claim_path is None or c["path"] == claim_path})},
        "ask": {"ok": ok["ask"], "count": len(my_asks), "answered_by_other": answered_by_other},
        "answer": {"ok": ok["answer"], "count": len(my_answers), "asks_answered": answered, "correct": correct},
        "stages_succeeded": [s for s in STAGES if ok[s]],
        "stages_failed": [s for s in STAGES if not ok[s]],
        "failures": [{"stage": s, "reason": why[s]} for s in STAGES if not ok[s]],
        "all_four": all(ok.values()),
        "evidence_level": evidence_level(who.get(member)),
    }


def main(argv=None):
    ap = argparse.ArgumentParser(description="the S8 scripted non-Claude member")
    ap.add_argument("--klatch-bin", required=True)
    ap.add_argument("--room", required=True)
    ap.add_argument("--name", required=True)
    ap.add_argument("--spec", required=True)
    ap.add_argument("--claim")
    ap.add_argument("--need", action="append", default=[])
    ap.add_argument("--timeout", type=float, default=300)
    ap.add_argument("--out")
    a = ap.parse_args(argv)
    with open(a.spec) as f:
        held = parse_spec(f.read())
    env = dict(os.environ, KLATCH_NAME=a.name)
    client = klatch_client.Client(a.klatch_bin, env=env)
    try:
        rec = Bot(client, a.room, held, needs=a.need, claim_path=a.claim).run(timeout=a.timeout)
    finally:
        client.close()
    text = json.dumps(rec, indent=2, sort_keys=True)
    if a.out:
        with open(a.out, "w") as f:
            f.write(text + "\n")
    else:
        print(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
