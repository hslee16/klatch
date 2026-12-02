//! A file that its parent declares `#[cfg(test)] mod name;` is test code, whatever it is called (#1865): the scan leaves it
//! out, as it leaves out `*_tests.rs`. A module with another cfg, or none, is shipped code and is read.

use super::allowlist::source_files;
use crate::store::test_dir::TestDir;

fn names(dir: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    source_files(dir, &mut found);
    let mut names: Vec<String> = found
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

#[test]
fn a_module_declared_cfg_test_is_left_out_and_the_others_are_read() {
    let tmp = TestDir::new("cfg_test_modules");
    let dir: &std::path::Path = &tmp;
    let mod_rs = "mod shipped;\n#[cfg(test)]\nmod a;\n#[cfg(test)]\n#[cfg(target_os = \"linux\")]\nmod b;\n#[cfg(not(test))]\nmod d;\n#[cfg(feature = \"x\")]\nmod e;\n#[cfg(test)]\npub mod p;\n";
    std::fs::write(dir.join("mod.rs"), mod_rs).unwrap();
    for f in ["shipped", "a", "b", "d", "e", "p", "undeclared"] {
        std::fs::write(dir.join(format!("{f}.rs")), "fn f() {}\n").unwrap();
    }
    assert_eq!(
        names(dir),
        ["d.rs", "e.rs", "mod.rs", "shipped.rs", "undeclared.rs"]
    );
}

#[test]
fn a_directory_without_a_mod_rs_reads_every_file() {
    let tmp = TestDir::new("cfg_test_modules_none");
    let dir: &std::path::Path = &tmp;
    std::fs::write(dir.join("a.rs"), "fn f() {}\n").unwrap();
    assert_eq!(names(dir), ["a.rs"]);
}
