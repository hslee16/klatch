//! A source guard for #2248: key material must not pass through plain (unwiped) buffers in `keys/`. Whether a buffer
//! is wiped when dropped cannot be observed from a test for heap buffers (the drop frees them), so what is checked is
//! the construction: the calls that leave plain copies are not used outside test code, and the wiping helpers are.

fn production(file: &str) -> String {
    let path = format!("{}/src/keys/{file}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    // the unit tests follow the code in each file; only the code before them matters
    match text.find("#[cfg(test)]\nmod tests") {
        Some(i) => text[..i].to_string(),
        None => text,
    }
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
