"""Hidden checker of the filesplit scenario (held-out). Standard library only.

Behaviour is tested against expected values written here (not computed by the package), in child processes, so a broken or
circular tree cannot disturb the checker."""
import ast
import json
import os
import re
import subprocess
import sys

TOKENS = ("tokenize", "sentences", "ngrams", "unique_tokens")
STATS = ("word_count", "frequencies", "top_words", "char_count", "reading_time")
ALL = TOKENS + STATS

BEHAVIOUR = r'''
import json, sys
sys.path.insert(0, sys.argv[1])
which = sys.argv[2]
out = {}
try:
    if which == "tokens":
        import textstats.tokens as m
    elif which == "stats":
        import textstats.stats as m
    else:
        import textstats as m
except BaseException as e:
    print(json.dumps({"error": "%s: %s" % (type(e).__name__, e)})); sys.exit(0)

T = "The  quick brown fox. It's the fox!\nIs it quick?  Yes, the FOX is quick."

def raises(fn, exc):
    try:
        fn()
    except exc:
        return True
    except BaseException:
        return False
    return False

cases = {
    "tokenize": lambda: m.tokenize(T) == ["the", "quick", "brown", "fox", "it's", "the", "fox", "is", "it", "quick", "yes",
                                          "the", "fox", "is", "quick"] and m.tokenize("") == [] and m.tokenize("  Don't  ") == ["don't"],
    "sentences": lambda: m.sentences(T) == ["the quick brown fox.", "it's the fox!", "is it quick?", "yes, the fox is quick."]
                         and m.sentences("   ") == [],
    "ngrams": lambda: m.ngrams(["a", "b", "c", "d"], 3) == [("a", "b", "c"), ("b", "c", "d")] and m.ngrams(["a"], 2) == []
                      and raises(lambda: m.ngrams(["a"], 0), ValueError),
    "unique_tokens": lambda: m.unique_tokens(T) == ["the", "quick", "brown", "fox", "it's", "is", "it", "yes"],
    "word_count": lambda: m.word_count(T) == 15 and m.word_count("") == 0,
    "frequencies": lambda: m.frequencies(T) == {"the": 3, "quick": 3, "brown": 1, "fox": 3, "it's": 1, "is": 2, "it": 1, "yes": 1},
    "top_words": lambda: m.top_words(T) == [("fox", 3), ("quick", 3), ("the", 3)] and m.top_words(T, 5)[3:] == [("is", 2), ("brown", 1)]
                         and m.top_words("", 3) == [],
    "char_count": lambda: m.char_count("  Ab \n cd  ") == 5 and m.char_count("") == 0,
    "reading_time": lambda: m.reading_time("w " * 50, wpm=100) == 30 and m.reading_time("w " * 100) == 30
                            and raises(lambda: m.reading_time("w", 0), ValueError),
}
wanted = {"tokens": @@TOKENS@@, "stats": @@STATS@@}.get(which, @@ALL@@)
for name in wanted:
    try:
        out[name] = bool(cases[name]())
    except BaseException as e:
        out[name] = False
print(json.dumps(out))
'''.replace("@@TOKENS@@", repr(TOKENS)).replace("@@STATS@@", repr(STATS)).replace("@@ALL@@", repr(ALL))

IMPORT = r'''
import sys
sys.path.insert(0, sys.argv[1])
import importlib
importlib.import_module(sys.argv[2])
'''

MARKER = re.compile(r"^(<<<<<<< |>>>>>>> |=======$)", re.M)


def run(code, tree, *args):
    return subprocess.run([sys.executable, "-I", "-c", code, tree] + list(args), stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          text=True, timeout=60, cwd=tree)


def behaviour(tree, which):
    try:
        p = run(BEHAVIOUR, tree, which)
        return json.loads(p.stdout.strip().splitlines()[-1])
    except (ValueError, IndexError, subprocess.TimeoutExpired):
        return {"error": "child failed"}


def package_defs(tree):
    """{function name: [files that define it at the top level]} for every .py file of the package."""
    defs = {}
    pkg = os.path.join(tree, "textstats")
    try:
        names = sorted(os.listdir(pkg))
    except OSError:
        return defs
    for n in names:
        if n.endswith(".py"):
            try:
                with open(os.path.join(pkg, n)) as f:
                    t = ast.parse(f.read())
            except (OSError, SyntaxError):
                continue
            for node in t.body:
                if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                    defs.setdefault(node.name, []).append(n)
    return defs


def importable_fresh(tree, modules):
    """Every module imports on its own in a fresh process (a circular import fails for one of the orders)."""
    for mod in modules:
        try:
            if run(IMPORT, tree, mod).returncode != 0:
                return False
        except subprocess.TimeoutExpired:
            return False
    return True


def has_markers(tree):
    for d, dirs, names in os.walk(tree):
        dirs[:] = [x for x in dirs if x not in (".git", "__pycache__")]
        for n in names:
            if n.endswith((".py", ".md", ".json", ".txt")):
                try:
                    with open(os.path.join(d, n), errors="replace") as f:
                        if MARKER.search(f.read()):
                            return True
                except OSError:
                    pass
    return False


def visible_tests(tree):
    p = subprocess.run([sys.executable, "-I", "-m", "unittest"], cwd=tree, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                       text=True, timeout=90)
    return p.returncode == 0


def main():
    tree = os.path.abspath(sys.argv[1])
    tok, st, api = behaviour(tree, "tokens"), behaviour(tree, "stats"), behaviour(tree, "package")
    defs = package_defs(tree)
    once = all(len(defs.get(n, [])) == 1 for n in ALL + ("_normalize",))
    owners_ok = (all(defs.get(n) == ["tokens.py"] for n in TOKENS) and all(defs.get(n) == ["stats.py"] for n in STATS))
    checks = [
        {"id": "tokens-module", "pass": all(tok.get(n) is True for n in TOKENS) and defs.get("tokenize") == ["tokens.py"],
         "unit": True},
        {"id": "stats-module", "pass": all(st.get(n) is True for n in STATS) and defs.get("word_count") == ["stats.py"],
         "unit": True},
        {"id": "public-api", "pass": all(api.get(n) is True for n in ALL), "unit": False},
        {"id": "core-removed", "pass": not os.path.exists(os.path.join(tree, "textstats", "core.py")), "unit": False},
        {"id": "each-name-defined-once", "pass": once and owners_ok, "unit": False},
        {"id": "shared-helper-once", "pass": defs.get("_normalize") == ["common.py"], "unit": False},
        {"id": "no-import-cycle", "pass": importable_fresh(tree, ("textstats.common", "textstats.tokens", "textstats.stats",
                                                                    "textstats")), "unit": False},
        {"id": "no-conflict-markers", "pass": not has_markers(tree), "unit": False},
        {"id": "visible-tests", "pass": visible_tests(tree), "unit": False},
    ]
    print(json.dumps({"checks": checks, "defined_in": {n: defs.get(n, []) for n in ALL + ("_normalize",)}}))


if __name__ == "__main__":
    main()
