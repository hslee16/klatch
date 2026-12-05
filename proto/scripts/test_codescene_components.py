#!/usr/bin/env python3
"""Tests for proto/scripts/codescene-components (#1457). Standard library only. No test calls CodeScene or any external
host."""
import importlib.machinery
import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
SCRIPT = os.path.join(HERE, "codescene-components")


def load_module():
    loader = importlib.machinery.SourceFileLoader("codescene_components", SCRIPT)
    spec = importlib.util.spec_from_loader("codescene_components", loader)
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)
    return mod


def clean_env(**extra):
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_") and k != "CODESCENE_TOKEN"}
    env["GIT_CONFIG_GLOBAL"] = os.devnull
    env["GIT_CONFIG_SYSTEM"] = os.devnull
    env.update(extra)
    return env


def run(*args, env=None, cwd=None):
    return subprocess.run([sys.executable, "-I", SCRIPT, *args], capture_output=True, text=True,
                          env=env if env is not None else clean_env(), cwd=cwd, timeout=60)


def make_repo(files, components):
    """A throwaway git repo (index only) with the given files and a components file; returns (root, components_path)."""
    root = tempfile.mkdtemp(prefix="cs-components-test.")
    subprocess.run(["git", "init", "-q", root], check=True, env=clean_env())
    for rel, body in files.items():
        path = os.path.join(root, rel)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as f:
            f.write(body)
    subprocess.run(["git", "-C", root, "add", "-A"], check=True, env=clean_env())
    cpath = os.path.join(root, "components.json")
    with open(cpath, "w") as f:
        json.dump(components, f)
    return root, cpath


GOOD = [{"name": "a", "patterns": ["src/a/**"]}, {"name": "b", "patterns": ["src/b/**", "tools/*.sh"]}]
GOOD_FILES = {"src/a/x.rs": "", "src/b/y.py": "", "tools/t.sh": "", "README.md": "docs"}


class PartitionCheck(unittest.TestCase):
    def test_real_tree_is_an_exact_partition(self):
        r = run("check", "--root", REPO)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_good_fixture_passes(self):
        root, c = make_repo(GOOD_FILES, GOOD)
        r = run("check", "--root", root, "--components", c)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_file_in_two_components_fails(self):
        comps = GOOD + [{"name": "c", "patterns": ["src/a/x.rs"]}]
        root, c = make_repo(GOOD_FILES, comps)
        r = run("check", "--root", root, "--components", c)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("src/a/x.rs", r.stdout + r.stderr)
        self.assertIn("more than one", r.stdout + r.stderr)

    def test_uncovered_source_file_fails(self):
        root, c = make_repo({**GOOD_FILES, "newdir/z.ts": ""}, GOOD)
        r = run("check", "--root", root, "--components", c)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("newdir/z.ts", r.stdout + r.stderr)

    def test_uncovered_extensionless_script_fails_but_plain_file_is_fine(self):
        root, c = make_repo({**GOOD_FILES, "bin/tool": "#!/usr/bin/env bash\n", "bin/LICENSE": "text"}, GOOD)
        r = run("check", "--root", root, "--components", c)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("bin/tool", r.stdout + r.stderr)
        self.assertNotIn("bin/LICENSE", r.stdout + r.stderr)

    def test_empty_component_fails(self):
        comps = GOOD + [{"name": "empty", "patterns": []}]
        root, c = make_repo(GOOD_FILES, comps)
        r = run("check", "--root", root, "--components", c)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("empty", r.stdout + r.stderr)

    def test_glob_matching_nothing_fails(self):
        comps = [{"name": "a", "patterns": ["src/a/**", "gone/**"]}, GOOD[1]]
        root, c = make_repo(GOOD_FILES, comps)
        r = run("check", "--root", root, "--components", c)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("gone/**", r.stdout + r.stderr)

    def test_glob_semantics(self):
        m = load_module()
        self.assertTrue(m.glob_match("src/a/**", "src/a/b/c.rs"))
        self.assertTrue(m.glob_match("src/*.rs", "src/x.rs"))
        self.assertFalse(m.glob_match("src/*.rs", "src/sub/x.rs"))
        self.assertFalse(m.glob_match("src/a/**", "src/ab/c.rs"))


class FileListCheck(unittest.TestCase):
    """check --file-list FILE --root-prefix PREFIX: offline partition check against a saved analysis file list (#1542)."""

    def listing(self, lines):
        d = tempfile.mkdtemp(prefix="cs-list-test.")
        path = os.path.join(d, "files.txt")
        with open(path, "w") as f:
            f.write("\n".join(lines) + "\n")
        return path

    def test_prefixed_list_that_is_a_partition_passes(self):
        root, c = make_repo(GOOD_FILES, GOOD)
        lst = self.listing(["klatch/src/a/x.rs", "klatch/src/b/y.py", "klatch/tools/t.sh", ""])
        r = run("check", "--root", root, "--components", c, "--file-list", lst, "--root-prefix", "klatch")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_unmatched_file_is_reported_even_without_a_source_suffix(self):
        root, c = make_repo(GOOD_FILES, GOOD)
        lst = self.listing(["klatch/src/a/x.rs", "klatch/src/b/y.py", "klatch/tools/t.sh",
                            "klatch/proto/THIRD-PARTY-LICENSES.txt"])
        r = run("check", "--root", root, "--components", c, "--file-list", lst, "--root-prefix", "klatch/")
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertIn("klatch/proto/THIRD-PARTY-LICENSES.txt", r.stderr)
        self.assertIn("in no component", r.stderr)

    def test_doubly_matched_file_is_reported(self):
        comps = GOOD + [{"name": "c", "patterns": ["src/a/x.rs"]}]
        root, c = make_repo(GOOD_FILES, comps)
        lst = self.listing(["klatch/src/a/x.rs", "klatch/src/b/y.py", "klatch/tools/t.sh"])
        r = run("check", "--root", root, "--components", c, "--file-list", lst, "--root-prefix", "klatch")
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertIn("more than one", r.stderr)
        self.assertIn("klatch/src/a/x.rs", r.stderr)

    def test_list_without_the_prefix_matches_nothing(self):
        root, c = make_repo(GOOD_FILES, GOOD)
        lst = self.listing(["src/a/x.rs", "src/b/y.py", "tools/t.sh"])
        r = run("check", "--root", root, "--components", c, "--file-list", lst, "--root-prefix", "klatch")
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertIn("src/a/x.rs", r.stderr)

    def test_missing_list_file_is_a_clean_error(self):
        root, c = make_repo(GOOD_FILES, GOOD)
        r = run("check", "--root", root, "--components", c, "--file-list", "/nonexistent/list.txt")
        self.assertEqual(r.returncode, 2, r.stdout + r.stderr)
        self.assertNotIn("Traceback", r.stderr)


class Formats(unittest.TestCase):
    def test_csv_has_no_header_two_columns_one_line_per_glob(self):
        root, c = make_repo(GOOD_FILES, GOOD)
        r = run("csv", "--root", root, "--components", c)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout.splitlines(), ["a,src/a/**", "b,src/b/**", "b,tools/*.sh"])

    def test_csv_refuses_a_comma_in_a_name_or_glob(self):
        for comps in ([{"name": "a,b", "patterns": ["x/**"]}], [{"name": "ab", "patterns": ["x,y/**"]}]):
            root, c = make_repo(GOOD_FILES, comps)
            r = run("csv", "--root", root, "--components", c)
            self.assertNotEqual(r.returncode, 0)
            self.assertEqual(r.stdout, "")
            self.assertIn("comma", r.stderr)

    def test_json_shape(self):
        root, c = make_repo(GOOD_FILES, GOOD)
        r = run("json", "--root", root, "--components", c)
        self.assertEqual(json.loads(r.stdout), GOOD)

    def test_json_leading_slash(self):
        root, c = make_repo(GOOD_FILES, GOOD)
        r = run("json", "--leading-slash", "--root", root, "--components", c)
        self.assertEqual(json.loads(r.stdout)[1]["patterns"], ["/src/b/**", "/tools/*.sh"])

    def test_root_prefix_is_default_empty_for_csv_and_json(self):
        root, c = make_repo(GOOD_FILES, GOOD)
        self.assertEqual(json.loads(run("json", "--root", root, "--components", c).stdout), GOOD)

    def test_root_prefix_prefixes_every_csv_glob(self):
        root, c = make_repo(GOOD_FILES, GOOD)
        r = run("csv", "--root-prefix", "klatch", "--root", root, "--components", c)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout.splitlines(), ["a,klatch/src/a/**", "b,klatch/src/b/**", "b,klatch/tools/*.sh"])

    def test_root_prefix_accepts_slashes_around_it(self):
        root, c = make_repo(GOOD_FILES, GOOD)
        r = run("csv", "--root-prefix", "/klatch/", "--root", root, "--components", c)
        self.assertEqual(r.stdout.splitlines()[0], "a,klatch/src/a/**")

    def test_root_prefix_prefixes_json_and_combines_with_leading_slash(self):
        root, c = make_repo(GOOD_FILES, GOOD)
        r = run("json", "--root-prefix", "klatch", "--root", root, "--components", c)
        self.assertEqual(json.loads(r.stdout)[1]["patterns"], ["klatch/src/b/**", "klatch/tools/*.sh"])
        r = run("json", "--root-prefix", "klatch", "--leading-slash", "--root", root, "--components", c)
        self.assertEqual(json.loads(r.stdout)[1]["patterns"], ["/klatch/src/b/**", "/klatch/tools/*.sh"])

    def test_root_prefix_refuses_a_comma_in_the_prefix_for_csv(self):
        root, c = make_repo(GOOD_FILES, GOOD)
        r = run("csv", "--root-prefix", "a,b", "--root", root, "--components", c)
        self.assertNotEqual(r.returncode, 0)
        self.assertEqual(r.stdout, "")

    def test_csv_help_says_it_is_for_on_prem_only(self):
        r = run("csv", "--help")
        self.assertIn("on-prem", r.stdout)
        self.assertIn("Cloud", r.stdout)

    def test_real_components_file_loads_and_has_the_planned_areas(self):
        r = run("json", "--root", REPO)
        names = {c["name"] for c in json.loads(r.stdout)}
        for want in ("gateway", "store", "domain", "klatch-server", "klatch-bench", "clients", "coordbench"):
            self.assertIn(want, names)


class NoApply(unittest.TestCase):
    """#1542: the Cloud components PUT returned 404 even for an empty list, so there is no apply subcommand."""

    def test_apply_is_not_a_subcommand(self):
        r = run("apply", "--project-id", "42", "--dry-run")
        self.assertEqual(r.returncode, 2, r.stdout + r.stderr)
        self.assertIn("invalid choice", r.stderr)

    def test_help_does_not_offer_apply_or_a_token(self):
        for args in (("--help",), ("check", "--help")):
            r = run(*args)
            self.assertEqual(r.returncode, 0, r.stderr)
            out = r.stdout.lower()
            self.assertNotIn("apply", out)
            self.assertNotIn("codescene_token", out)

    def test_module_docstring_does_not_offer_apply(self):
        self.assertNotIn("codescene-components apply", load_module().__doc__)


if __name__ == "__main__":
    unittest.main()
