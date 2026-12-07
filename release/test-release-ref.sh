#!/usr/bin/env bash
# A release must be built and published from the tag it names, not from the ref the workflow was dispatched from (#2404).
# On the manual trigger the dispatch ref is `main` by default, and a checkout without a `ref:` takes it. So release.yml
# resolves the tag to one commit and every checkout of a release job takes that commit. The workflows are read as text and
# the resolve step is run as it stands in the file. No network, nothing is dispatched.
# shellcheck disable=SC2015,SC2016
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
ROOT="${RELEASE_REF_ROOT:-$(cd "$here/.." && pwd)}"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-relref.XXXXXX")"
trap 'rm -rf "$work"' EXIT

python3 -I - "$ROOT/.github/workflows/release.yml" "$ROOT/.github/workflows/build-release.yml" "$work/resolve.sh" <<'PY'
import re, sys
release, build, resolve_out = sys.argv[1:4]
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

def checkout_refs(lines):
    """the `ref:` of every actions/checkout step in these lines (None when it has none)"""
    steps = []
    for line in lines:
        if re.match(r"^      - ", line):
            steps.append([line])
        elif steps:
            steps[-1].append(line)
    refs = []
    for step in steps:
        if not any(re.search(r"uses:\s*actions/checkout@", l) for l in step):
            continue
        found = [m.group(1).strip() for m in (re.match(r"^          ref:\s*(.*)$", l) for l in step) if m]
        refs.append(found[0] if found else None)
    return refs

b, r = jobs(build), jobs(release)

check(re.search(r"(?m)^      ref:\n(        .*\n)*?        type: string$", open(build, encoding="utf-8").read()),
      "build-release.yml declares a string input `ref`")
n = 0
for name, lines in b.items():
    for ref in checkout_refs(lines):
        n += 1
        check(ref == "${{ inputs.ref }}", "build-release.yml job %s: checkout takes inputs.ref (got %s)" % (name, ref))
check(n >= 5, "build-release.yml: found %d checkouts (at least five expected)" % n)

source = r.get("source", [])
want_tag = "refs/tags/${{ github.event.release.tag_name || inputs.tag }}"
check(checkout_refs(source) == [want_tag], "release.yml job source checks out the tag, fully qualified (got %s)" % checkout_refs(source))
check("      sha: ${{ steps.resolve.outputs.sha }}" in source, "release.yml job source outputs the commit as sha")
check(not any(re.match(r"^    (if|environment):", l) for l in source), "release.yml job source always runs and needs no approval")

pinned = "${{ needs.source.outputs.sha }}"
def needs_of(lines):
    for l in lines:
        m = re.match(r"^    needs:\s*(.*)$", l)
        if m:
            return re.findall(r"[A-Za-z0-9_-]+", m.group(1))
    return []

build_job = r.get("build", [])
check("      ref: " + pinned in build_job, "release.yml job build passes the tag's commit to build-release.yml")
check("source" in needs_of(build_job), "release.yml job build needs source")
m = 0
for name, lines in r.items():
    if name == "source":
        continue
    for ref in checkout_refs(lines):
        m += 1
        check(ref == pinned, "release.yml job %s: checkout takes the tag's commit (got %s)" % (name, ref))
        check("source" in needs_of(lines), "release.yml job %s needs source" % name)
check(m >= 2, "release.yml: found %d publish checkouts (at least two expected)" % m)

# the resolve step's script, to run as it is
body, i = [], 0
while i < len(source) and source[i].strip() not in ("id: resolve", "- id: resolve"):
    i += 1
while i < len(source) and not re.match(r"^        run: \|\s*$", source[i]):
    i += 1
for line in source[i + 1:]:
    if not (line.startswith("          ") or line.strip() == ""):
        break
    body.append(line[10:])
check(body, "release.yml job source has a resolve step with a script")
open(resolve_out, "w").write("\n".join(body) + "\n")
sys.exit(1 if fails else 0)
PY

# the resolve step gives the commit of the checked out tag (also for an annotated tag), and fails outside a checkout
git init -q "$work/repo"
g() { git -C "$work/repo" -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }
g commit -q --allow-empty -m A
a="$(g rev-parse HEAD)"
g tag -a -m r v0.2.0a1
g commit -q --allow-empty -m B
g checkout -q refs/tags/v0.2.0a1
: > "$work/output"
(cd "$work/repo" && TAG=v0.2.0a1 GITHUB_OUTPUT="$work/output" bash "$work/resolve.sh") > "$work/last.out" 2>&1 \
  && grep -qx "sha=$a" "$work/output" && echo "  ok  the resolve step outputs the tag's commit" \
  || { echo "FAIL  the resolve step: $(cat "$work/last.out" "$work/output")" >&2; exit 1; }
mkdir "$work/empty"
: > "$work/output"
if (cd "$work/empty" && TAG=v0.2.0a1 GIT_CEILING_DIRECTORIES="$work" GITHUB_OUTPUT="$work/output" bash "$work/resolve.sh") > "$work/last.out" 2>&1 \
  || [ -s "$work/output" ]; then
  echo "FAIL  the resolve step must fail, with no output, when there is no commit" >&2
  exit 1
fi
echo "  ok  the resolve step fails with no output when there is no commit"
