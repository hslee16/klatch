#!/usr/bin/env bash
# A release must be built and published from the tag it names (#2404). A manual run takes the ref it is dispatched from
# (`main` by default), so release.yml refuses every run whose ref is not the tag, and no release job checks out any other
# ref. Choosing a ref from an input instead would run that code with the default branch's cache access (CodeQL
# actions/cache-poisoning). The workflows are read as text and the guard step is run as it stands in the file. No
# network, nothing is dispatched.
# shellcheck disable=SC2015,SC2016
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
ROOT="${RELEASE_REF_ROOT:-$(cd "$here/.." && pwd)}"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-relref.XXXXXX")"
trap 'rm -rf "$work"' EXIT

python3 -I - "$ROOT/.github/workflows/release.yml" "$ROOT/.github/workflows/build-release.yml" "$work/guard.sh" <<'PY'
import re, sys
release, build, guard_out = sys.argv[1:4]
fails = []

def check(cond, what):
    print(("  ok  " if cond else "FAIL  ") + what)
    if not cond:
        fails.append(what)

def jobs(path):
    """{job name: its lines}, comments dropped"""
    out, job, injobs = {}, None, False
    for line in open(path, encoding="utf-8").read().split("\n"):
        if line.lstrip().startswith("#"):
            continue
        if line == "jobs:":
            injobs = True
            continue
        m = re.match(r"^  ([A-Za-z0-9_-]+):\s*$", line)
        if injobs and m:
            job = m.group(1)
            out[job] = []
        elif job:
            out[job].append(line)
    return out

def steps_using(lines, action):
    steps = []
    for line in lines:
        if re.match(r"^      - ", line):
            steps.append([line])
        elif steps:
            steps[-1].append(line)
    return [s for s in steps if any(re.search(r"uses:\s*%s@" % re.escape(action), l) for l in s)]

def needs_of(lines):
    for l in lines:
        m = re.match(r"^    needs:\s*(.*)$", l)
        if m:
            return re.findall(r"[A-Za-z0-9_-]+", m.group(1))
    return []

b, r = jobs(build), jobs(release)

n = 0
for path, all_jobs in (("build-release.yml", b), ("release.yml", r)):
    for name, lines in all_jobs.items():
        for step in steps_using(lines, "actions/checkout"):
            n += 1
            other = [l.strip() for l in step if re.match(r"^\s+(ref|repository):", l)]
            check(not other, "%s job %s: the checkout takes the run's own commit (got %s)" % (path, name, other))
        for step in steps_using(lines, "astral-sh/setup-uv"):
            check("          enable-cache: false" in step, "%s job %s: setup-uv uses no cache" % (path, name))
check(n >= 7, "found %d checkouts in the release workflows (at least seven expected)" % n)

guard = r.get("tag-ref", [])
check(guard, "release.yml has the job tag-ref")
check(not any(re.match(r"^    (if|environment|needs):", l) for l in guard), "release.yml job tag-ref always runs, first")

def reaches_guard(name, seen=()):
    return any(d == "tag-ref" or (d not in seen and reaches_guard(d, seen + (d,))) for d in needs_of(r.get(name, [])))

for name, lines in r.items():
    if name == "tag-ref":
        continue
    check(reaches_guard(name), "release.yml job %s waits for tag-ref" % name)
    conditions = [l for l in lines if re.match(r"^    if:", l)]
    check(not any(re.search(r"always\(|failure\(|cancelled\(", l) for l in conditions),
          "release.yml job %s does not run when a needed job failed" % name)

body, i = [], 0
while i < len(guard) and not re.match(r"^        run: \|\s*$", guard[i]):
    i += 1
for line in guard[i + 1:]:
    if not (line.startswith("          ") or line.strip() == ""):
        break
    body.append(line[10:])
check(body, "release.yml job tag-ref has a script")
check("          TAG: ${{ github.event.release.tag_name || inputs.tag }}" in guard, "release.yml job tag-ref reads the tag")
open(guard_out, "w").write("\n".join(body) + "\n")
sys.exit(1 if fails else 0)
PY

fails=0
guard() { # description, tag, ref, want (pass|fail)
  local got=fail
  if TAG="$2" GITHUB_REF="$3" bash "$work/guard.sh" > "$work/last.out" 2>&1; then got=pass; fi
  if [ "$got" = "$4" ]; then echo "  ok  $1"; else echo "FAIL  $1: gave $got: $(cat "$work/last.out")" >&2; fails=1; fi
}
guard "a run of the tag passes" v0.2.0a1 refs/tags/v0.2.0a1 pass
guard "a run from main is refused" v0.2.0a1 refs/heads/main fail
grep -q -- '--ref v0.2.0a1' "$work/last.out" && echo "  ok  the refusal says how to run it" || { echo "FAIL  the refusal: $(cat "$work/last.out")" >&2; fails=1; }
guard "a run of another tag is refused" v0.2.0a1 refs/tags/v0.2.0a2 fail
guard "a run of a branch named like the tag is refused" v0.2.0a1 refs/heads/v0.2.0a1 fail
guard "the tag must be spelled as the ref" v0.2.0-alpha.1 refs/tags/v0.2.0a1 fail
guard "an empty tag is refused" "" refs/heads/main fail
exit "$fails"
