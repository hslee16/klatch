"""What S2 reads about claims and recovery (#1367). Standard library only; nothing here starts a process.

Three things, none with a threshold or a pass mark (SPEC S2 sets none; the questions are in the pull request):

  claim events         a `klatch claim` call and its result, read from an agent's stream: granted ("claimed PATH for Ns"),
                       refused ("refused: PATH is claimed by X for another Ns" or "refused (rule): ..."), or neither (a usage
                       error is no event). Each keeps the harness clock reading of its result.
  recovery()           time_to_recover_s as SPEC S2 defines it: from the first conflict or refusal until the last change is in
                       the final file. The first conflict is the first git conflict in any agent's Bash result or the first
                       refused claim, whichever came first; the last change is in the final file when the hidden checker first
                       passed every unit (run.first_pass, found by polling every --poll-s seconds and once more at the end, so
                       it is an upper bound with that resolution).
  policy()             the #909 possible_overwrite warning and the merge:main claim policy as observations: how often the text
                       of the warning reached an agent, how often an agent claimed merge:main and was granted or refused, the
                       store's claim_yields (the rows the warning is derived from) and deadlock refusals.
"""
import re

REFUSED = re.compile(r"^\s*refused(?: \([\w.-]+\))?:", re.M)
POSSIBLE_OVERWRITE = re.compile(r"possible_overwrite|This may be an overwrite", re.I)
NOTE = ("observations only: no threshold, pass mark or policy judgement is applied (SPEC S2 sets none). possible_overwrite_seen "
        "counts the warning's text in tool results and hook output an agent received, so it is 0 unless an agent read it (the "
        "event itself is derived by `klatch stuck`, not stored); merge_main_claims counts only claims typed as `klatch claim "
        "ROOM merge:main`, which the S2 prompts do not ask for; claim_yields is the store's count of claim_yields rows "
        "(deadlock marks, releases and takes), an upper bound on what the warning could flag")


def claim_paths(command, klatch_bin):
    """The paths of the `klatch claim ROOM PATH` calls in command: the room is the first word after the verb that is not a
    flag, the path the second. A call with no path gives none."""
    b = re.escape(klatch_bin) if klatch_bin else r"klatch"
    out = []
    for m in re.finditer(b + r"\s+(?:-\S+\s+)*claim\b([^\n;&|]*)", command or ""):
        words = [w.strip("\"'") for w in m.group(1).split() if not w.startswith("-")]
        if len(words) >= 2:
            out.append(words[1])
    return out


def claim_events(command, text, klatch_bin, t):
    """[{"t", "path", "outcome"}] for the klatch claim calls in command, from their result text."""
    text = text or ""
    out = []
    for path in claim_paths(command, klatch_bin):
        if re.search(r"^claimed " + re.escape(path) + r" for ", text, re.M):
            out.append({"t": t, "path": path, "outcome": "granted"})
        elif REFUSED.search(text):
            out.append({"t": t, "path": path, "outcome": "refused"})
    return out


def recovery(first_pass, events):
    """The time_to_recover_s record. events: [{"t", "kind"}] with kind git_conflict or claim_refusal; one with no clock reading
    is ignored. null (with a reason) when nothing went wrong, when the file never passed, or when it passed before the first
    event (nothing was left to recover from)."""
    timed = sorted((e for e in events if isinstance(e.get("t"), (int, float))), key=lambda e: e["t"])
    rec = {"time_to_recover_s": None, "first_event_s": None, "kind": None, "recovered_at_s": None, "reason": None,
           "limit": "recovered_at_s is the first checker pass of every unit (polling resolution, see --poll-s); the first event "
                    "is the first git conflict or refused klatch claim an agent's stream shows"}
    if not timed:
        rec["reason"] = "no git conflict or claim refusal was seen in any agent's stream"
        return rec
    rec["first_event_s"], rec["kind"] = round(timed[0]["t"], 3), timed[0]["kind"]
    if first_pass is None:
        rec["reason"] = "the final file never passed every unit, so there was no recovery"
        return rec
    rec["recovered_at_s"] = round(first_pass, 3)
    if first_pass < timed[0]["t"]:
        rec["reason"] = "the final file passed before the first conflict or refusal was seen"
        return rec
    rec["time_to_recover_s"] = round(first_pass - timed[0]["t"], 3)
    return rec


def policy(states, is_k, store):
    """The claim_policy record. states: agent -> StreamState; is_k: the arm has a klatch store; store: the store metrics or None."""
    if not is_k:
        return {"possible_overwrite_seen": None, "merge_main_claims": None, "claim_yields": None, "claims_refused_deadlock": None,
                "claim_refusals_seen": None, "reason": "no klatch in this arm (a B arm has no claims, no stuck events and no merge:main claim)",
                "note": NOTE}
    events = [e for s in states.values() for e in s.claim_events]
    merge = [e for e in events if e["path"] == "merge:main"]
    store = store or {}
    return {"possible_overwrite_seen": sum(s.possible_overwrite_seen for s in states.values()),
            "merge_main_claims": {"granted": sum(e["outcome"] == "granted" for e in merge),
                                  "refused": sum(e["outcome"] == "refused" for e in merge)},
            "claim_yields": store.get("claim_yields"), "claims_refused_deadlock": store.get("claims_refused_deadlock"),
            "claim_refusals_seen": sum(e["outcome"] == "refused" for e in events), "reason": None, "note": NOTE}


def first_events(states):
    """[{"t", "kind"}]: each agent's first git conflict and first refused claim, for recovery()."""
    out = []
    for s in states.values():
        if s.first_conflict_t is not None:
            out.append({"t": s.first_conflict_t, "kind": "git_conflict"})
        refused = [e["t"] for e in s.claim_events if e["outcome"] == "refused" and e["t"] is not None]
        if refused:
            out.append({"t": min(refused), "kind": "claim_refusal"})
    return out

