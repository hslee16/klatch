#!/usr/bin/env python3
"""Can the second need-info trigger of the dm nudge fire? Replay a recorded exchange through klatch's rules (#1376, #1255).

    python3 -I experiments/adoption/replay_needinfo.py --history FILE [--members N]

FILE is the text of `klatch history` (rooms under `[room]` headers, rows `[seq ts sender] body`). Every message is handed
to every other poster of its room as it arrives, as a member that waits receives it, and the rules of
proto/klatch/src/domain/dm.rs and asks.rs (ported here; the tests hold the constants to the source) say which nudge that
member would see. second_rounds lists every second `need-info #N:` after an `info #N:` and why the second-round rule did
or did not answer. Reads files only: no process, no model, no store.
"""
import argparse
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.append(os.path.join(os.path.dirname(HERE), "dm-adoption"))
from metric import parse  # noqa: E402

MESSAGES = 4
THRESHOLDS = (MESSAGES, 6)
WINDOW = 64
ROUND_NOTE_MAX = 40
_VALID_NAME = re.compile(r"^[A-Za-z0-9_.-]{1,40}$")
_CLARIFY = re.compile(r"^(need-info|info) #([0-9]+)(.*)$", re.S)
_NOTE = re.compile(r"^ \(([^)]*)\)")


def parse_clarification(body):
    """(is need-info, ask number, text), or None when the body is not a structured word."""
    m = _CLARIFY.match(body)
    if not m:
        return None
    after = m.group(3)
    note = _NOTE.match(after)
    if note and _plain(note.group(1)):
        after = after[note.end():]
    if not after.startswith(":"):
        return None
    return m.group(1) == "need-info", int(m.group(2)), after[1:].strip()


def _plain(note):
    return 0 < len(note) <= ROUND_NOTE_MAX and all(" " <= c <= "~" and c != "(" for c in note)


def crossing_exchange(me, rows, shown):
    """(peer, run length) when the 4-message rule answers for `me`; rows are (seq, sender, body)."""
    if not rows:
        return None
    last = rows[-1][1]
    other = next((r[1] for r in reversed(rows) if r[1] != last), None)
    if other is None or me not in (last, other):
        return None
    peer = other if me == last else last
    length = 0
    for r in reversed(rows):
        if r[1] not in (last, other):
            break
        length += 1
    if length < MESSAGES or not _VALID_NAME.match(peer):
        return None
    run = rows[-length:]
    for t in reversed(THRESHOLDS):
        crossing = next((r for r in run[t - 1:] if r[1] == peer), None) if length >= t else None
        if crossing and crossing[0] in shown:
            return peer, length
    return None


def _is_word(row, speaker, need, ask):
    c = parse_clarification(row[2])
    return row[1] == speaker and c is not None and c[:2] == (need, ask)


def _second_rounds(me, rows):
    """(index of the first need-info, index of the second) of each peer's first second round with `me`."""
    done = set()
    for i, (_, peer, body) in enumerate(rows):
        c = parse_clarification(body)
        if peer == me or peer in done or not c or not c[0]:
            continue
        first = next((j for j in range(i) if _is_word(rows[j], peer, True, c[1])), None)
        if first is None:
            continue
        between = rows[first + 1:i]
        if any(_is_word(r, me, False, c[1]) for r in between) and not any(_is_word(r, peer, True, c[1]) for r in between):
            done.add(peer)
            yield first, i


def clarification_round(me, rows, shown):
    for first, i in _second_rounds(me, rows):
        seq, peer, _ = rows[i]
        if seq in shown and _VALID_NAME.match(peer):
            return peer, sum(1 for r in rows[first:i + 1] if r[1] in (me, peer))
    return None


def dm_nudge(me, rows, shown):
    """(peer, count, trigger) or None: the 4-message rule answers first."""
    for trigger, rule in (("crossing_exchange", crossing_exchange), ("clarification_round", clarification_round)):
        found = rule(me, rows, shown)
        if found:
            return found + (trigger,)
    return None


def _dm_times(rooms):
    """{(member, member): time of the first message} of every dm that exists."""
    out = {}
    for name, msgs in rooms.items():
        parts = name.split(".")
        if len(parts) == 3 and parts[0] == "dm" and msgs:
            out[frozenset(parts[1:])] = min(m[1] for m in msgs)
    return out


def _replay_message(out, room, window, me, dms):
    seq, ts, sender = window[-1][:3]
    rows = [(m[0], m[2], m[3]) for m in window]
    exists = lambda peer: dms.get(frozenset((me, peer)), ts + 1) <= ts
    found = dm_nudge(me, rows, [seq])
    if found and not exists(found[0]):
        out["nudges"].append({"room": room, "seq": seq, "member": me, "peer": found[0], "n": found[1], "trigger": found[2]})
    if clarification_round(me, rows, [seq]):
        why = "dm_exists" if exists(sender) else found[2]
        out["second_rounds"].append({"room": room, "seq": seq, "member": me,
                                     "fired": why == "clarification_round", "why": why})


def replay(rooms, members=None):
    """{"nudges": [...], "second_rounds": [...]}. `members` is the size of the shared room; a room of fewer than three is
    never nudged. Without it the room is taken to have a third, silent member, as the measurement scenario's observer."""
    out = {"nudges": [], "second_rounds": []}
    dms = _dm_times(rooms)
    for room, msgs in rooms.items():
        if room.startswith("dm.") or (members is not None and members < 3):
            continue
        msgs = sorted(msgs)
        posters = sorted({m[2] for m in msgs})
        for i, msg in enumerate(msgs):
            window = msgs[max(0, i + 1 - WINDOW):i + 1]
            for me in posters:
                if me != msg[2]:
                    _replay_message(out, room, window, me, dms)
    return out


def main(argv=None):
    p = argparse.ArgumentParser(description="replay an exchange through klatch's dm nudge rules (#1376)")
    p.add_argument("--history", required=True, help="the text of `klatch history`")
    p.add_argument("--members", type=int, help="members of the shared room (fewer than 3 are never nudged)")
    a = p.parse_args(argv)
    with open(a.history) as f:
        print(json.dumps(replay(parse(f.read()), a.members), sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
