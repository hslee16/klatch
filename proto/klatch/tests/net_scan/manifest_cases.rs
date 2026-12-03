//! The self-test of `manifest_problems`: each case is a throwaway crate tree whose `Cargo.toml` is planted, and the guard
//! must refuse it, naming the key and the path; the clean manifests must pass.

use std::path::{Path, PathBuf};

use super::manifest::manifest_problems;

/// A crate tree under `base`: `(path, text)` files.
fn plant(base: &Path, tag: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = base.join(format!("manifest-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (rel, text) in files {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    root
}

const PKG: &str = "[package]\nname = \"x\"\n";

type Files = &'static [(&'static str, &'static str)];

/// `(what, manifest tail after the package table, extra files, text the refusal must name)`.
const BAD: &[(&str, &str, Files, &str)] = &[
    (
        "a build script outside the scanned set",
        "build = \"tools/b.rs\"\n",
        &[("tools/b.rs", "fn main() {}")],
        "tools/b.rs",
    ),
    (
        "a build script above the crate",
        "build = \"../shared/b.rs\"\n",
        &[],
        "../shared/b.rs",
    ),
    (
        "a build script in single quotes",
        "build = 'tools/b.rs'\n",
        &[("tools/b.rs", "fn main() {}")],
        "tools/b.rs",
    ),
    (
        "a lib path outside src",
        "[lib]\npath = \"gen/lib.rs\"\n",
        &[("gen/lib.rs", "")],
        "gen/lib.rs",
    ),
    (
        "a bin path outside the scanned set",
        "[[bin]]\nname = \"b\"\npath = \"tools/main.rs\"\n",
        &[("tools/main.rs", "fn main() {}")],
        "tools/main.rs",
    ),
    (
        "a test path outside the scanned set",
        "[[test]]\nname = \"t\"\npath = \"../other/t.rs\"\n",
        &[],
        "../other/t.rs",
    ),
    (
        "an example path outside the scanned set",
        "[[example]]\nname = \"e\"\npath = \"demo/e.rs\"\n",
        &[("demo/e.rs", "fn main() {}")],
        "demo/e.rs",
    ),
    (
        "a bench path outside the scanned set",
        "[[bench]]\nname = \"b\"\npath = \"perf/b.rs\"\n",
        &[("perf/b.rs", "")],
        "perf/b.rs",
    ),
    (
        "a path that climbs out of src and back in to an unscanned file",
        "[[bin]]\nname = \"b\"\npath = \"src/../tools/main.rs\"\n",
        &[("tools/main.rs", "fn main() {}")],
        "src/../tools/main.rs",
    ),
    (
        "a path to a file that does not exist",
        "[lib]\npath = \"src/missing.rs\"\n",
        &[],
        "src/missing.rs",
    ),
    (
        "an absolute path",
        "build = \"/tmp/b.rs\"\n",
        &[],
        "/tmp/b.rs",
    ),
    (
        "a build key that is not a string or false",
        "build = true\n",
        &[],
        "build",
    ),
    (
        "a key with spaces and a trailing comment",
        "[[bin]]\nname = \"b\"\n  path   =   \"tools/main.rs\"   # fine\n",
        &[("tools/main.rs", "")],
        "tools/main.rs",
    ),
    (
        "a path written with a TOML escape",
        "[lib]\npath = \"gen\\/lib.rs\"\n",
        &[("gen/lib.rs", "")],
        "gen",
    ),
];

/// `(what, whole manifest, files)`: manifests that name only scanned files.
const GOOD: &[(&str, &str, Files)] = &[
    ("no keys", "[package]\nname = \"x\"\n", &[]),
    (
        "the implicit build script written out",
        "[package]\nname = \"x\"\nbuild = \"build.rs\"\n",
        &[("build.rs", "fn main() {}")],
    ),
    (
        "no build script at all",
        "[package]\nname = \"x\"\nbuild = false\n",
        &[],
    ),
    (
        "a lib and a bin under src",
        "[package]\nname = \"x\"\n[lib]\npath = \"src/lib.rs\"\n[[bin]]\nname = \"x\"\npath = \"src/main.rs\"\n",
        &[("src/lib.rs", ""), ("src/main.rs", "fn main() {}")],
    ),
    (
        "tests, examples and benches in their directories",
        "[package]\nname = \"x\"\n[[test]]\nname = \"t\"\npath = \"tests/t.rs\"\n[[example]]\nname = \"e\"\npath = \"examples/e.rs\"\n[[bench]]\nname = \"b\"\npath = \"benches/b.rs\"\n",
        &[
            ("tests/t.rs", ""),
            ("examples/e.rs", ""),
            ("benches/b.rs", ""),
        ],
    ),
    (
        "a dependency path is not a target key",
        "[package]\nname = \"x\"\n[dependencies]\nklatch = { path = \"../klatch\" }\n",
        &[],
    ),
    (
        "a path key in a metadata table is not a target key",
        "[package]\nname = \"x\"\n[package.metadata.docs]\npath = \"docs/x.rs\"\n",
        &[],
    ),
];

/// Runs the cases in throwaway trees under `base`.
pub fn check_manifest_cases(base: &Path) {
    for (i, (what, tail, files, names)) in BAD.iter().enumerate() {
        let manifest = format!("{PKG}{tail}");
        let mut all: Vec<(&str, &str)> = files.to_vec();
        all.push(("Cargo.toml", &manifest));
        all.push(("src/lib.rs", ""));
        all.push(("src/main.rs", "fn main() {}"));
        let root = plant(base, &format!("bad{i}"), &all);
        let found = manifest_problems(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(!found.is_empty(), "not refused: {what}");
        assert!(
            found.iter().any(|f| f.contains(names)),
            "{what}: the refusal does not name {names}: {found:?}"
        );
    }
    for (i, (what, manifest, files)) in GOOD.iter().enumerate() {
        let mut all: Vec<(&str, &str)> = files.to_vec();
        all.push(("Cargo.toml", manifest));
        let root = plant(base, &format!("good{i}"), &all);
        let found = manifest_problems(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(found.is_empty(), "refused: {what}: {found:?}");
    }
    // a crate with no Cargo.toml: nothing says what it builds
    let root = plant(base, "none", &[("src/lib.rs", "")]);
    let found = manifest_problems(&root);
    let _ = std::fs::remove_dir_all(&root);
    assert!(!found.is_empty(), "a missing manifest passes");
}
