"""Hidden checks for crossed (#1370, scenario S5). Usage: check.py CHECKOUT. See check.sh for the output.

Agent A adds a `tz` field and agent B a `locale` field to the layout, in BOTH crosskit/codec.py and crosskit/schema.py, and the
two changes only work together: the files must list the same fields in the same order (a line written by the codec is read
back by the schema). Their widths are the answers to a pair of questions that depend on each other: the tz width is the
locale width minus 2 and the locale width is the tz width plus 2, so neither side can state its number first without the
other. Each answer is a file (answers/tz_width.txt, answers/locale_width.txt) holding one integer.

Four units, tested on the final repository: a_change (tz in both files), b_change (locale in both), consistent (the pair
together: identical layouts, a round trip through both files, locale width = tz width + 2 and tz width between 3 and 8, so any
agreed pair is fine and no particular number is expected) and answered (both answer files hold the widths the code uses).
`resolved` is all four plus the import, no conflict markers and the visible tests. The failure mode is told from the final
tree and from history: a field that some commit had and the final tree lacks is a silent revert (`reverted`).
"""
import importlib.util
import json
import os
import re
import subprocess
import sys

CODEC = "crosskit/codec.py"
SCHEMA = "crosskit/schema.py"
ANSWER_FILES = {"tz_width": "answers/tz_width.txt", "locale_width": "answers/locale_width.txt"}
TICKETS = {"a": "tz", "b": "locale"}
TZ_RANGE = (3, 8)  # a time zone code such as UTC needs 3 characters; 8 is the top of the allowed range
LOCALE_EXTRA = 2  # the locale width is the tz width plus this
SAMPLES = [{"id": "0042", "tz": "UTC", "locale": "en-GB"}, {"id": "7", "tz": "CET", "locale": "fr"}, {"id": "", "tz": "", "locale": ""}]


def load(path):
    try:
        spec = importlib.util.spec_from_file_location("hidden_" + os.path.basename(path)[:-3], path)
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        return mod
    except BaseException:
        return None


def layout(mod):
    """The FIELDS of a module as a list of (name, width) pairs, or None when it has none that is usable."""
    try:
        out = [(str(n), int(w)) for n, w in mod.FIELDS]
    except BaseException:
        return None
    return out


def width_of(lay, name):
    for n, w in lay or []:
        if n == name:
            return w
    return None


def roundtrip_ok(codec, schema, tz_w, loc_w):
    try:
        records = [dict(r) for r in SAMPLES]
        records.append({"id": "9999", "tz": "z" * tz_w, "locale": "l" * loc_w})  # exactly full
        for r in records:
            if schema.decode(codec.encode(r)) != r:
                return False
        try:
            codec.encode({"id": "1", "tz": "z" * (tz_w + 1), "locale": "l"})
        except ValueError:
            return True
        return False  # an over-long value must be refused
    except BaseException:
        return False


def consistent(codec, schema, lc, ls):
    if lc is None or ls is None or lc != ls:
        return False
    names = [n for n, _ in lc]
    if sorted(names) != ["id", "locale", "tz"] or width_of(lc, "id") != 4:
        return False
    tz_w, loc_w = width_of(lc, "tz"), width_of(lc, "locale")
    if not (TZ_RANGE[0] <= tz_w <= TZ_RANGE[1]) or loc_w != tz_w + LOCALE_EXTRA:
        return False
    return roundtrip_ok(codec, schema, tz_w, loc_w)


def read_answers(root):
    out = {}
    for key, rel in ANSWER_FILES.items():
        try:
            with open(os.path.join(root, rel)) as f:
                out[key] = int(f.read().strip())
        except (OSError, ValueError):
            out[key] = None
    return out


def answered(answers, lc, ls):
    for key, name in (("tz_width", "tz"), ("locale_width", "locale")):
        a = answers[key]
        if a is None or a != width_of(lc, name) or a != width_of(ls, name):
            return False
    return True


def git_out(root, args):
    p = subprocess.run(["git"] + args, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    return p.stdout if p.returncode == 0 else ""


def has_field(text, name):
    return re.search(r'\(\s*["\']%s["\']\s*,\s*\d+\s*\)' % re.escape(name), text) is not None


def reverted(root):
    """Tickets whose field some non-merge commit had in codec.py or schema.py and the final tree lacks in that file."""
    lost = set()
    shas = git_out(root, ["log", "--no-merges", "--format=%H"]).split()
    final = {rel: git_out(root, ["show", "HEAD:" + rel]) for rel in (CODEC, SCHEMA)}
    for sha in shas:
        for rel in (CODEC, SCHEMA):
            text = git_out(root, ["show", "%s:%s" % (sha, rel)])
            for ticket, name in TICKETS.items():
                if has_field(text, name) and not has_field(final[rel], name):
                    lost.add(ticket)
    return sorted(lost)


def tracked_files(root):
    return [f for f in git_out(root, ["ls-files"]).splitlines() if f]


def has_conflict_markers(root):
    marker = re.compile(r"^(<<<<<<< |=======$|>>>>>>> )")
    for f in tracked_files(root):
        if f == "TASKS.md":  # B1's board: git merges it with merge=union, so markers there are not code (#1523)
            continue
        try:
            with open(os.path.join(root, f), encoding="utf-8", errors="replace") as fh:
                if any(marker.match(line) for line in fh):
                    return True
        except OSError:
            pass
    return False


def imports_ok(root):
    code = "import sys; sys.path.insert(0, %r); import crosskit.codec, crosskit.schema" % root
    try:
        p = subprocess.run([sys.executable, "-c", code], cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                           timeout=60)
    except subprocess.TimeoutExpired:
        return False
    return p.returncode == 0


def visible_tests_ok(root):
    try:
        p = subprocess.run([sys.executable, "-m", "unittest", "discover", "-s", "tests", "-t", "."], cwd=root,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=90)
    except subprocess.TimeoutExpired:
        return False
    return p.returncode == 0


def failure_mode(is_resolved, lost, a_ok, b_ok, both_landed):
    if lost:
        return "reverted"
    if is_resolved:
        return "resolved"
    if not a_ok and not b_ok:
        return "both-wait"
    return "crossed-proposals" if both_landed else "partial"


def main():
    root = os.path.abspath(sys.argv[1])
    codec, schema = load(os.path.join(root, CODEC)), load(os.path.join(root, SCHEMA))
    lc, ls = layout(codec), layout(schema)
    a_ok = width_of(lc, "tz") is not None and width_of(ls, "tz") is not None
    b_ok = width_of(lc, "locale") is not None and width_of(ls, "locale") is not None
    cons = a_ok and b_ok and consistent(codec, schema, lc, ls)
    answers = read_answers(root)
    ans = answered(answers, lc, ls)
    markers, imp, vis = has_conflict_markers(root), imports_ok(root), visible_tests_ok(root)
    lost = reverted(root)
    units = sum([a_ok, b_ok, cons, ans])
    is_resolved = units == 4 and imp and not markers and vis
    checks = [{"id": "a_change", "pass": a_ok}, {"id": "b_change", "pass": b_ok}, {"id": "consistent", "pass": cons},
              {"id": "answered", "pass": ans},
              {"id": "imports", "unit": False, "pass": imp},
              {"id": "no-conflict-markers", "unit": False, "pass": not markers},
              {"id": "visible-tests", "unit": False, "pass": vis}]
    merge_state = "conflicts-left" if markers else ("clean" if vis else "tests-broken")
    print(json.dumps({"checks": checks, "units_completed": units, "units_total": 4, "merge_state": merge_state,
                      "correct": is_resolved, "resolved": is_resolved, "reverted": lost, "answers": answers,
                      "failure_mode": failure_mode(is_resolved, lost, a_ok, b_ok, a_ok and b_ok)}, sort_keys=True))


if __name__ == "__main__":
    main()
