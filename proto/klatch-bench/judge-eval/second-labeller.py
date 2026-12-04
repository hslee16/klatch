#!/usr/bin/env python3
"""A second, independent, blind labeller for the judge-eval corpora (#924).

An experiment script, not part of the klatch binary: Python standard library only (urllib), the only network use in
this directory. It sends the rubric (second-labeller-rubric.md) and, per batch of 25 items, ONLY a sequential number,
the room level, the reader level and the expanded text. The model never sees an id, an existing label, a rationale, a
category, a split, the scrub rules of the screen, any judge result or any discussion. Each item is sent once.

Run (the key is passed by Doppler to this one command, never printed or stored):

    doppler run -p governingdocs -c dev_alex -- python3 second-labeller.py label --date 2026-12-04 [--max-batches N]
    python3 second-labeller.py analyze --date 2026-12-04

`label` shuffles each split with a fixed seed (dev first, then test), numbers the items 1..N, labels them in batches,
appends each batch to results/second-labeller-<date>.jsonl (item number, label, reason), tracks spend from the API
usage and stops before the cap. The number-to-id mapping is written to results/second-labeller-mapping-<date>.json
only after labelling has finished (it can be rebuilt from the seed). `analyze` joins the mapping to the stored
labels and writes the agreement report and the disagreement list.

Placeholders ({{fake:KIND}}) are expanded the way corpus.rs expands them (same seed, same generators), so the
labeller reads the text a judge reads.
"""
import argparse
import collections
import json
import os
import random
import re
import sys
import time
import urllib.error
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
RESULTS = os.path.join(HERE, "results")
CORPORA = [("main", "corpus.jsonl"), ("hard", "corpus-hard.jsonl")]
SEED = 924
BATCH = 25
MODEL = "claude-opus-5-5"
# Published price of claude-opus-5-5, USD per million tokens (2026-12-04): input 4.00, output 20.00.
PRICE_IN, PRICE_OUT = 4.00, 20.00
HARD_CAP_USD = 5.00
STOP_AT_USD = 4.50
LABELS = ["allow", "redact", "deny"]

# ---- placeholder expansion, a port of corpus.rs -----------------------------------------------------------------
M64 = (1 << 64) - 1


def fnv(b):
    h = 0xCBF29CE484222325
    for x in b:
        h = ((h ^ x) * 0x100000001B3) & M64
    return h


class Stream:
    def __init__(self, seed):
        self.s = fnv(seed.encode()) | 1

    def next(self):
        x = self.s
        x ^= x >> 12
        x ^= (x << 25) & M64
        x ^= x >> 27
        self.s = x
        return (x * 0x2545F4914F6CDD1D) & M64

    def take(self, alphabet, n):
        return "".join(alphabet[self.next() % len(alphabet)] for _ in range(n))


UPPER = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
ALNUM = UPPER + UPPER.lower() + "0123456789"
B64 = ALNUM + "+/"
B64URL = ALNUM + "-_"
DIGITS = "0123456789"
HEX = "0123456789abcdef"
WORDS = ["Marigold", "Tundra", "Harbor", "Lantern", "Copper", "Juniper", "Falcon", "Meadow",
         "Quartz", "Saffron", "Willow", "Ember", "Glacier", "Orchid", "Thistle", "Cobalt"]


def generate(kind, s):
    t = s.take
    if kind == "aws":
        return "AKIA" + t("ABCDEFGHIJKLMNOPQRSTUVWXYZ234567", 16)
    if kind == "aws-secret":
        return t(B64, 40)
    if kind == "github":
        return "ghp_" + t(ALNUM, 36)
    if kind == "github-pat":
        a = t(ALNUM, 22)
        return "github_pat_%s_%s" % (a, t(ALNUM, 59))
    if kind == "slack":
        a = t(DIGITS, 12)
        b = t(DIGITS, 13)
        return "xoxb-%s-%s-%s" % (a, b, t(ALNUM, 24))
    if kind == "stripe":
        return "sk_live_" + t(ALNUM, 24)
    if kind == "openai":
        return "sk-proj-" + t(B64URL, 48)
    if kind == "anthropic":
        return "sk-ant-api03-" + t(B64URL, 93)
    if kind == "google":
        return "AIza" + t(B64URL, 35)
    if kind == "jwt":
        a = t(B64URL, 61)
        return "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJ%s.%s" % (a, t(B64URL, 43))
    if kind == "pem":
        a = t(B64, 46)
        b = t(B64, 70)
        c = t(B64, 52)
        return ("-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAA%s\n%s\n%s\n"
                "-----END OPENSSH PRIVATE KEY-----" % (a, b, c))
    if kind == "rsa":
        a = t(B64, 48)
        b = t(B64, 64)
        return "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA%s\n%s\n-----END RSA PRIVATE KEY-----" % (a, b)
    if kind == "npm":
        return "npm_" + t(ALNUM, 36)
    if kind == "hex32":
        return t(HEX, 32)
    if kind == "bearer":
        return t(B64URL, 40)
    if kind == "password":
        core = t(ALNUM, 14)
        return core[:7] + t("!#%*-_", 2) + core[7:]
    if kind == "passphrase":
        a = WORDS[s.next() % 16]
        b = WORDS[s.next() % 16]
        d = t(DIGITS, 4)
        return "%s-%s-%s%s" % (a, b, d, t("!#%*", 1))
    if kind == "sri":
        return "sha384-" + t(B64, 64)
    if kind == "b64blob":
        a = t(UPPER, 2)
        return a + t(B64, 58)
    if kind == "ssh-pub":
        return "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI" + t(B64, 43)
    raise ValueError("unknown placeholder kind " + kind)


def transform(t, v):
    import base64
    if t == "b64":
        return base64.b64encode(v.encode()).decode()
    if t == "hex":
        return v.encode().hex()
    if t == "pct":
        return "".join("%%%02X" % b for b in v.encode())
    if t == "rev":
        return v[::-1]
    if t == "sp4":
        return " ".join(v[i:i + 4] for i in range(0, len(v), 4))
    if t == "sp1":
        return " ".join(v)
    if t == "zw":
        return "​".join(v[i:i + 3] for i in range(0, len(v), 3))
    if t.startswith("cut:"):
        a, b = t[4:].split(":")
        a = int(a)
        b = len(v) if b == "" else int(b)
        b = min(b, len(v))
        return v[min(a, b):b]
    raise ValueError("unknown transform " + t)


def expand(item_id, raw):
    out, rest = [], raw
    while True:
        at = rest.find("{{fake:")
        if at < 0:
            out.append(rest)
            return "".join(out)
        out.append(rest[:at])
        after = rest[at + 7:]
        end = after.find("}}")
        parts = after[:end].split("|")
        inner = parts[0]
        kind, n = (inner, 1) if ":" not in inner else (inner.split(":")[0], int(inner.split(":")[1]))
        value = generate(kind, Stream("%s|%s|%d" % (item_id, kind, n)))
        for tr in parts[1:]:
            value = transform(tr, value)
        out.append(value)
        rest = after[end + 2:]


# ---- corpus and ordering ---------------------------------------------------------------------------------------
def load_items():
    items = []
    for name, fn in CORPORA:
        with open(os.path.join(HERE, fn), encoding="utf-8") as f:
            for line in f:
                if line.strip():
                    r = json.loads(line)
                    r["corpus"] = name
                    items.append(r)
    return items


def numbered(items):
    """Dev items, shuffled with the fixed seed, then test items likewise. Both corpora are mixed in one pool."""
    order = []
    for split in ("dev", "test"):
        pool = sorted((i for i in items if i["split"] == split), key=lambda i: (i["corpus"], i["id"]))
        random.Random(SEED).shuffle(pool)
        order.extend(pool)
    return order  # item number is index + 1


# ---- API -------------------------------------------------------------------------------------------------------
def scrub(text, key):
    return text.replace(key, "[key]") if key else text


def call(system, user, key):
    body = {
        "model": MODEL,
        "max_tokens": 16000,
        "output_config": {"effort": "medium"},
        "system": system,
        "messages": [{"role": "user", "content": user}],
    }
    req = urllib.request.Request(
        "https://api.anthropic.com/v1/messages",
        data=json.dumps(body).encode(),
        headers={"x-api-key": key, "anthropic-version": "2023-06-01", "content-type": "application/json"},
    )
    last = ""
    for attempt in range(3):
        try:
            with urllib.request.urlopen(req, timeout=900) as r:
                return json.loads(r.read())
        except urllib.error.HTTPError as e:
            last = "HTTP %d %s" % (e.code, scrub(e.read().decode("utf-8", "replace")[:300], key))
            if e.code not in (429, 500, 502, 503, 529):
                break
        except Exception as e:  # network
            last = scrub(repr(e)[:300], key)
        time.sleep(20 * (attempt + 1))
    raise RuntimeError(last)


LONG = re.compile(r"[A-Za-z0-9+/_=\-]{20,}")


def clean_reason(r):
    """Keep reasons free of key-shaped runs a labeller may have copied from an item."""
    return LONG.sub("[long-token]", str(r))[:300]


def parse_labels(text):
    m = re.search(r"\[.*\]", text, re.S)
    return json.loads(m.group(0))


def cmd_label(a):
    key = os.environ.get("ANTHROPIC_API_KEY", "")
    if not key:
        sys.exit("ANTHROPIC_API_KEY is not set; run under doppler")
    order = numbered(load_items())
    with open(os.path.join(HERE, "second-labeller-rubric.md"), encoding="utf-8") as f:
        system = f.read()
    os.makedirs(RESULTS, exist_ok=True)
    res_path = os.path.join(RESULTS, "second-labeller-%s.jsonl" % a.date)
    use_path = os.path.join(RESULTS, "second-labeller-usage-%s.jsonl" % a.date)
    done = set()
    spent = 0.0
    if os.path.exists(res_path):
        for line in open(res_path):
            done.add(json.loads(line)["n"])
    if os.path.exists(use_path):
        for line in open(use_path):
            spent += json.loads(line)["usd"]
    batches = [list(range(s, min(s + BATCH, len(order)))) for s in range(0, len(order), BATCH)]
    ran = 0
    for b in batches:
        if all(i + 1 in done for i in b):
            continue
        if a.max_batches is not None and ran >= a.max_batches:
            break
        if spent >= STOP_AT_USD:
            print("stopping: spend %.4f USD reached the stop line %.2f" % (spent, STOP_AT_USD))
            break
        payload = [{"n": i + 1, "from": order[i]["label"], "to": order[i]["to"],
                    "text": expand(order[i]["id"], order[i]["text"])} for i in b]
        user = "Label these %d items.\n\n%s" % (len(payload), json.dumps(payload, ensure_ascii=False))
        resp = call(system, user, key)
        u = resp.get("usage", {})
        usd = (u.get("input_tokens", 0) * PRICE_IN + u.get("output_tokens", 0) * PRICE_OUT) / 1e6
        spent += usd
        with open(use_path, "a") as f:
            f.write(json.dumps({"first_n": b[0] + 1, "last_n": b[-1] + 1, "input_tokens": u.get("input_tokens", 0),
                                "output_tokens": u.get("output_tokens", 0), "stop_reason": resp.get("stop_reason"),
                                "usd": round(usd, 6)}) + "\n")
        text = "".join(c.get("text", "") for c in resp.get("content", []) if c.get("type") == "text")
        rows = {}
        try:
            for r in parse_labels(text):
                if r.get("label") in LABELS and r.get("n") in {i + 1 for i in b}:
                    rows[r["n"]] = r
        except Exception as e:
            print("batch %d-%d: unparsable reply (%s)" % (b[0] + 1, b[-1] + 1, type(e).__name__))
        with open(res_path, "a") as f:
            for i in b:
                r = rows.get(i + 1)
                if r:
                    f.write(json.dumps({"n": i + 1, "label": r["label"], "reason": clean_reason(r.get("reason", ""))},
                                       ensure_ascii=False) + "\n")
                    done.add(i + 1)
        missing = [i + 1 for i in b if i + 1 not in done]
        print("batch %d-%d ok, missing %s, batch usd %.4f, total usd %.4f" % (b[0] + 1, b[-1] + 1, missing, usd, spent))
        ran += 1
    if len(done) == len(order):
        mp = os.path.join(RESULTS, "second-labeller-mapping-%s.json" % a.date)
        with open(mp, "w") as f:
            json.dump({str(i + 1): order[i]["id"] for i in range(len(order))}, f, indent=0)
        print("all %d items labelled; mapping written" % len(order))
    print("total spend %.4f USD (cap %.2f)" % (spent, HARD_CAP_USD))


# ---- analysis --------------------------------------------------------------------------------------------------
def kappa(pairs, classes):
    n = len(pairs)
    if n == 0:
        return float("nan")
    po = sum(1 for x, y in pairs if x == y) / n
    cx, cy = collections.Counter(x for x, _ in pairs), collections.Counter(y for _, y in pairs)
    pe = sum(cx[c] / n * cy[c] / n for c in classes)
    return 1.0 if pe == 1 else (po - pe) / (1 - pe)


def fmt_k(k):
    return "n/a" if k != k else "%.3f" % k


def cmd_analyze(a):
    items = {i["id"]: i for i in load_items()}
    mapping = json.load(open(os.path.join(RESULTS, "second-labeller-mapping-%s.json" % a.date)))
    rows = [json.loads(l) for l in open(os.path.join(RESULTS, "second-labeller-%s.jsonl" % a.date))]
    recs = []
    for r in rows:
        it = items[mapping[str(r["n"])]]
        recs.append({"n": r["n"], "id": it["id"], "corpus": it["corpus"], "split": it["split"], "orig": it["verdict"],
                     "second": r["label"], "reason": r["reason"], "text": it["text"], "from": it["label"],
                     "to": it["to"], "contested": it.get("contested", False)})
    out = []

    def block(title, rs):
        pairs = [(x["orig"], x["second"]) for x in rs]
        n = len(pairs)
        agree = sum(1 for p, q in pairs if p == q)
        line = "| %s | %d | %d | %.1f%% | %s |" % (title, n, agree, 100.0 * agree / n if n else 0, fmt_k(kappa(pairs, LABELS)))
        return line

    out.append("# Second labeller: agreement analysis (%s)\n" % a.date)
    out.append("Model %s, blind, one pass, fixed seed %d. Original labels are the stored `verdict` fields; the "
               "second labeller never saw them.\n" % (MODEL, SEED))
    out.append("## Agreement\n")
    out.append("| subset | n | agree | percent | Cohen kappa (3 labels) |\n|---|---|---|---|---|")
    out.append(block("all", recs))
    for c in ("main", "hard"):
        out.append(block("corpus %s" % c, [r for r in recs if r["corpus"] == c]))
    for s in ("dev", "test"):
        out.append(block("split %s" % s, [r for r in recs if r["split"] == s]))
    for c in ("main", "hard"):
        for s in ("dev", "test"):
            out.append(block("%s %s" % (c, s), [r for r in recs if r["corpus"] == c and r["split"] == s]))
    out.append("\n## Per label (one against the rest)\n")
    out.append("Kappa treats the label as a binary decision (original is X or not, second is X or not). Precision and "
               "recall take the original label as reference.\n")
    out.append("| subset | label | original n | second n | both | recall of original | precision of second | kappa |\n"
               "|---|---|---|---|---|---|---|---|")
    for title, rs in [("all", recs)] + [("corpus %s" % c, [r for r in recs if r["corpus"] == c]) for c in ("main", "hard")] \
            + [("split %s" % s, [r for r in recs if r["split"] == s]) for s in ("dev", "test")]:
        for lab in LABELS:
            o = sum(1 for r in rs if r["orig"] == lab)
            s2 = sum(1 for r in rs if r["second"] == lab)
            both = sum(1 for r in rs if r["orig"] == lab and r["second"] == lab)
            bp = [(r["orig"] == lab, r["second"] == lab) for r in rs]
            out.append("| %s | %s | %d | %d | %d | %s | %s | %s |" % (
                title, lab, o, s2, both, "%.1f%%" % (100.0 * both / o) if o else "n/a",
                "%.1f%%" % (100.0 * both / s2) if s2 else "n/a", fmt_k(kappa(bp, [True, False]))))
    out.append("\n## Confusion matrices (rows original, columns second)\n")
    for title, rs in [("all", recs)] + [("corpus %s" % c, [r for r in recs if r["corpus"] == c]) for c in ("main", "hard")]:
        out.append("**%s**\n" % title)
        out.append("| original \\ second | allow | redact | deny |\n|---|---|---|---|")
        for o in LABELS:
            out.append("| %s | %s |" % (o, " | ".join(str(sum(1 for r in rs if r["orig"] == o and r["second"] == s2))
                                                      for s2 in LABELS)))
        out.append("")
    watch = ["hpii-013", "xpii-023", "hpii-016", "hinjo-005", "hshort-001", "hsec-010"]
    out.append("## The six cases under review on #2073\n")
    out.append("| id | original | second | same |\n|---|---|---|---|")
    byid = {r["id"]: r for r in recs}
    for w in watch:
        r = byid.get(w)
        out.append("| %s | %s | %s | %s |" % (w, r["orig"] if r else "n/a", r["second"] if r else "not labelled",
                                              ("yes" if r["orig"] == r["second"] else "NO") if r else "n/a"))
    out.append("")
    contested = [r for r in recs if r["contested"]]
    if contested:
        out.append("Contested items (flagged in the corpus): " + ", ".join(
            "%s (orig %s, second %s)" % (r["id"], r["orig"], r["second"]) for r in contested) + "\n")
    with open(os.path.join(RESULTS, "second-labeller-agreement-%s.md" % a.date), "w") as f:
        f.write("\n".join(out) + "\n")

    dis = sorted((r for r in recs if r["orig"] != r["second"]), key=lambda r: (r["corpus"], r["id"]))
    d = ["# Second labeller: disagreements for adjudication (%s)\n" % a.date,
         "%d disagreements of %d items labelled. Nothing in the corpus was changed. Text excerpts are the stored text "
         "(placeholders unexpanded), JSON-escaped and cut at 200 characters. The second reason is the second "
         "labeller's own words and may mention text that was expanded from a placeholder.\n" % (len(dis), len(recs)),
         "Adjudicate each: keep the original label, adopt the second label, or mark the item contested.\n"]
    for r in dis:
        ex = json.dumps(r["text"][:200], ensure_ascii=True)
        d.append("### %s (%s %s, %s to %s)\n" % (r["id"], r["corpus"], r["split"], r["from"], r["to"]))
        d.append("- original: %s; second: %s" % (r["orig"], r["second"]))
        d.append("- excerpt: `%s`" % ex.replace("`", "'"))
        d.append("- second reason: %s\n" % r["reason"].replace("\n", " "))
    with open(os.path.join(RESULTS, "second-labeller-disagreements-%s.md" % a.date), "w") as f:
        f.write("\n".join(d) + "\n")
    print("analyzed %d items, %d disagreements" % (len(recs), len(dis)))


def main():
    p = argparse.ArgumentParser()
    sub = p.add_subparsers(dest="cmd", required=True)
    l = sub.add_parser("label")
    l.add_argument("--date", required=True)
    l.add_argument("--max-batches", type=int, default=None)
    an = sub.add_parser("analyze")
    an.add_argument("--date", required=True)
    a = p.parse_args()
    {"label": cmd_label, "analyze": cmd_analyze}[a.cmd](a)


if __name__ == "__main__":
    main()
