"""Audit the CLAUDE_CONFIG_DIR that B1 and B1-roles agents share (#1545, hypotheses of #1520).

    python3 -I experiments/coordbench/configaudit.py CONFIG_DIR [--root AGENT=CLONE_PATH ...]

Three questions, answered from the files alone (no model, no network, nothing outside the directory given):
  H1  does .claude.json (or any JSON file there) name another agent's clone path, as a key or a value?
  H2  is there a CLAUDE.md, agents/, skills/ or commands/ entry that a later session could load?
  H3  did the run leave any file beyond the Claude Code housekeeping set seen in the real B1 records (an uncounted side channel)?
The report holds paths, sizes and agent names, never file contents. Exit status 1 when anything is found. The run harness
calls audit() at the end of a B1 run and stores the result as messaging_verified.config_audit."""
import json
import os
import stat
import sys

# Files and directories real B1 runs left (#1545, comment of 2026-12-06): everything else counts as unexpected.
KNOWN_FILES = frozenset(""".claude.json policy-limits.json policy-limits.json.signature.json policy-limits.json.stamp.json
remote-settings.json remote-settings.json.synced-at""".split())
KNOWN_PREFIXES = ("backups/.claude.json.backup.", "plugins/store/", "plugins/plugin-directory-cache")
INSTRUCTION_TOP = ("CLAUDE.md", "agents", "skills", "commands")


def _files(base):
    """relative path -> (bytes, kind) for every non-directory under base (a fifo or socket included, never followed)."""
    out = {}
    for root, _, names in os.walk(base):
        for n in names:
            p = os.path.join(root, n)
            try:
                st = os.lstat(p)
            except OSError:
                continue
            out[os.path.relpath(p, base)] = (st.st_size, "file" if stat.S_ISREG(st.st_mode) else "special")
    return out


def snapshot(base):
    """Start-of-run state for the baseline argument: relative path -> (bytes, mtime_ns). A fresh run directory has none."""
    snap = {}
    for rel in _files(base):
        st = os.lstat(os.path.join(base, rel))
        snap[rel] = (st.st_size, st.st_mtime_ns)
    return snap


def _strings(node, where):
    if isinstance(node, dict):
        for k, v in node.items():
            yield str(k), where + "/" + str(k)
            yield from _strings(v, where + "/" + str(k))
    elif isinstance(node, list):
        for i, v in enumerate(node):
            yield from _strings(v, "%s[%d]" % (where, i))
    elif isinstance(node, str):
        yield node, where


def _known(rel):
    return rel in KNOWN_FILES or rel.startswith(KNOWN_PREFIXES)


def _h1(base, roots, files):
    leaks, parsed = [], True
    for rel in sorted(files):
        if not rel.endswith(".json") and ".json." not in rel or files[rel][1] != "file":
            continue
        try:
            with open(os.path.join(base, rel)) as f:
                doc = json.load(f)
        except (OSError, ValueError):
            if rel == ".claude.json":
                parsed = False
            continue
        seen = set()
        for text, where in _strings(doc, ""):
            for agent, path in sorted(roots.items()):
                if path and path in text and (agent, where) not in seen:
                    seen.add((agent, where))
                    leaks.append({"file": rel, "agent": agent, "where": where.split("/")[1] if where.count("/") else where})
    return {"parsed": parsed, "leaks": leaks}


def _h2(files):
    entries = sorted(r for r in files if r.split(os.sep)[0] in INSTRUCTION_TOP)
    # Whether Claude Code reads these under --setting-sources local needs a session; the audit does not guess.
    return {"entries": entries, "loads_under_setting_sources_local": "unverified"}


def _h3(base, files, baseline):
    changed = {}
    for rel, (size, kind) in files.items():
        if baseline is not None and rel in baseline and baseline[rel] == (size, os.lstat(os.path.join(base, rel)).st_mtime_ns):
            continue
        changed[rel] = size
    unexpected = [{"path": r, "bytes": changed[r]} for r in sorted(changed) if not _known(r)]
    return {"written_count": len(changed), "written_bytes": sum(changed.values()), "unexpected": unexpected}


def audit(base, roots=None, baseline=None):
    """roots: agent name -> that agent's clone path. baseline: snapshot() taken at the start of the run, None for a fresh directory."""
    roots = dict(roots or {})
    files = _files(base)
    rep = {"h1_clone_paths": _h1(base, roots, files), "h2_instructions": _h2(files), "h3_side_channel": _h3(base, files, baseline)}
    found = rep["h1_clone_paths"]["leaks"] or rep["h2_instructions"]["entries"] or rep["h3_side_channel"]["unexpected"]
    rep["status"] = "findings" if found else "clean"
    return rep


def render(rep):
    h1, h2, h3 = rep["h1_clone_paths"], rep["h2_instructions"], rep["h3_side_channel"]
    lines = ["config audit: %s" % rep["status"],
             "H1 clone paths in shared JSON: %d leak(s)%s" % (len(h1["leaks"]), "" if h1["parsed"] else " (.claude.json did not parse)")]
    lines += ["  %s: agent %s at %s" % (x["file"], x["agent"], x["where"]) for x in h1["leaks"]]
    lines.append("H2 instruction entries: %d (load under --setting-sources local: %s)" % (len(h2["entries"]), h2["loads_under_setting_sources_local"]))
    lines += ["  " + e for e in h2["entries"]]
    lines.append("H3 files written: %d, %d bytes; unexpected: %d" % (h3["written_count"], h3["written_bytes"], len(h3["unexpected"])))
    lines += ["  %s (%d bytes)" % (x["path"], x["bytes"]) for x in h3["unexpected"]]
    return "\n".join(lines)


def main(argv):
    args, roots, base, i = list(argv), {}, None, 0
    while i < len(args):
        if args[i] == "--root" and i + 1 < len(args):
            name, _, path = args[i + 1].partition("=")
            roots[name] = path
            i += 2
        else:
            base, i = args[i], i + 1
    if not base or not os.path.isdir(base):
        print("usage: configaudit.py CONFIG_DIR [--root AGENT=CLONE_PATH ...]", file=sys.stderr)
        return 2
    rep = audit(base, roots)
    print(render(rep))
    return 1 if rep["status"] == "findings" else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
