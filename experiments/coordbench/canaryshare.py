"""The share of the results of real drivers whose canaries ran in the same session (#3073). A record with `billing` or
`canaries` came from a real driver; a fake driver runs none and is not counted."""


def share(records):
    """{"real_runs", "ran"}, or None when no record is of a real driver."""
    real = [r for r in records if r.get("billing") or r.get("canaries")]
    if not real:
        return None
    return {"real_runs": len(real), "ran": sum(1 for r in real if (r.get("canaries") or {}).get("ok"))}


def lines(share_):
    if not share_:
        return []
    return ["Canaries: %d of %d real-driver runs ran them in the same session (target: all)." % (share_["ran"], share_["real_runs"]), ""]
