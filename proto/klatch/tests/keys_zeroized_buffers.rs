//! A source guard for #2248: key material must not pass through plain (unwiped) buffers in `keys/`. Whether a buffer
//! is wiped when dropped cannot be observed from a test for heap buffers (the drop frees them), so what is checked is
//! the construction: the calls that leave plain copies are not used outside test code, and the wiping helpers are.

mod net_scan;

fn production(file: &str) -> String {
    let path = format!("{}/src/keys/{file}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    shipped(&text)
}

/// The shipped code of a source file, comments blanked: only what a `#[cfg(test)]` gates is left out, so code after a
/// test module is still read (#2470) and neither a test nor a comment satisfies a presence check.
fn shipped(text: &str) -> String {
    net_scan::shipped_code(&net_scan::strip_comments(text))
}

fn banned(file: &str, needles: &[&str]) {
    let code = production(file);
    for n in needles {
        assert!(
            !code.contains(n),
            "keys/{file} still uses `{n}`, which leaves a plain copy of key material (#2248)"
        );
    }
}

#[test]
fn the_key_file_is_not_read_into_a_plain_buffer() {
    banned("file.rs", &["std::fs::read(", "fs::read_to_string("]);
    assert!(production("file.rs").contains("read_secret"));
}

#[test]
fn hex_is_not_built_one_formatted_string_per_byte() {
    for f in ["key.rs", "linux.rs", "bundle.rs"] {
        banned(f, &["format!(\"{b:02x}\")"]);
    }
    banned("linux.rs", &["fn hex(bytes: &[u8]) -> String"]);
}

#[test]
fn the_secret_service_reply_is_not_decoded_into_a_plain_string() {
    // only the reply of `lookup` holds the key; the other uses of stdout in this file read busctl answers
    let code = production("linux.rs");
    let imp = &code[code.find("impl KeySource for SecretService").expect("impl")..];
    let get = &imp[..imp.find("fn put").expect("put")];
    assert!(
        !get.contains("from_utf8_lossy"),
        "SecretService::get decodes the reply into a plain String"
    );
    assert!(get.contains("Zeroizing::new(out.stdout)"));
}

#[test]
fn the_recovery_code_text_and_bytes_are_wiped_buffers() {
    let code = production("recovery.rs");
    let restore = &code[code.find("pub fn restore").expect("restore")..];
    assert!(
        restore.contains("Zeroizing"),
        "restore holds the typed code and decoded bytes in plain buffers"
    );
}

#[test]
fn the_bundle_is_written_without_plain_format_temporaries() {
    let code = production("bundle.rs");
    let write = &code[code.find("pub fn write").expect("write")..];
    let write = &write[..write.find("pub fn read").expect("read")];
    assert!(
        !write.contains("format!"),
        "Bundle::write builds each secret line with format!"
    );
    let read = &code[code.find("pub fn read").expect("read")..];
    assert!(
        !read.contains("read_to_string"),
        "Bundle::read grows a plain String"
    );
}

#[test]
fn a_plain_read_after_a_test_module_is_seen() {
    for item in [
        "#[cfg(test)]\nmod tests {\n    fn t() {}\n}\n",
        "#[cfg(test)]\nmod tests;\n",
        "#[cfg(test)]\nmod tests {}\n#[cfg(test)]\nfn t() {}\n",
    ] {
        let text = format!("fn a() {{}}\n{item}fn late(p: &str) {{ std::fs::read(p); }}\n");
        assert!(shipped(&text).contains("std::fs::read("), "after {item:?}");
    }
}

#[test]
fn test_code_and_comments_are_not_read() {
    // wherever the test item stands and whatever it is called: it neither trips a ban nor satisfies a presence check
    let text = "// read_secret\n#[cfg(test)]\nfn t() { std::fs::read(p); read_secret(); }\n\
                #[cfg(test)]\nmod other_tests {\n    // Zeroizing\n    fn t() { read_to_string(); }\n}\nfn b() {}\n";
    let code = shipped(text);
    for n in [
        "std::fs::read(",
        "read_secret",
        "Zeroizing",
        "read_to_string",
    ] {
        assert!(!code.contains(n), "{n} was read: {code:?}");
    }
    assert!(code.contains("fn b()"));
}

/// A `#[cfg(test)]` module holding a plain, a raw and a continued string literal over several lines.
const MULTI_LINE_TEST_LITERALS: &str = "#[cfg(test)]\nmod tests {\n    const A: &str = \"\nread_secret\n\";\n    \
    const B: &str = r#\"\nZeroizing\n\"#;\n    const C: &[u8] = b\"x\\\nstd::fs::read(\";\n}\nfn b() {}\n";

#[test]
fn the_later_lines_of_a_literal_in_test_code_are_not_read() {
    let code = shipped(MULTI_LINE_TEST_LITERALS);
    for n in ["read_secret", "Zeroizing", "std::fs::read("] {
        assert!(!code.contains(n), "{n} was read: {code:?}");
    }
    assert!(code.contains("fn b()"));
    assert_eq!(
        code.lines().count(),
        MULTI_LINE_TEST_LITERALS.lines().count()
    );
}

#[test]
fn the_later_lines_of_a_shipped_literal_are_still_read() {
    let text = "const A: &str = \"\nread_secret\n\";\nconst B: &str = r\"\nZeroizing\";\n#[cfg(test)]\nfn t() {}\n";
    let code = shipped(text);
    assert!(
        code.contains("read_secret") && code.contains("Zeroizing"),
        "{code:?}"
    );
}

#[test]
fn a_line_where_a_test_literal_ends_and_shipped_code_follows_is_kept() {
    let text = "#[cfg(test)]\nconst A: &str = \"\nend\"; fn late(p: &str) { std::fs::read(p); }\n";
    assert!(shipped(text).contains("std::fs::read("));
}
